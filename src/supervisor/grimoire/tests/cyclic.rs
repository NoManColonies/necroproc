//! Unit pins for cyclic ownership: edge registration (`register_edge`),
//! `solely_held` counting only `Direct` edges, and the eager-recompute
//! `restore_ownership` pass (promote-to-fixpoint incl. weak chains,
//! demote-redundant cyclic-only, DAG co-holds untouched, forest law,
//! alive law, idempotence / no oscillation, and the full pin rotation).

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::AtomicU32;
use std::sync::atomic::AtomicU64;

use parking_lot::Mutex;

use super::*;
use crate::entity::DependencyEdge;
use crate::entity::ProcessHandle;
use crate::supervisor::grimoire::PinnedRoot;
use crate::supervisor::grimoire::register_edge;

/// Build a bare handle attached to `meta`'s state channel and register
/// its weak ref in `grimoire.handles`.
fn seat_handle(grimoire: &Grimoire, name: &str, state: State) -> Arc<ProcessHandle> {
    let key = ProcessName::new(name);
    let meta = grimoire.metadata(&key).expect("configured");
    meta.state.send_replace(state);
    let (kill_tx, _kill_rx) = tokio::sync::mpsc::unbounded_channel();
    let handle = Arc::new(ProcessHandle {
        name: key.clone(),
        state: meta.state.clone(),
        pid: AtomicU32::new(0),
        spawned_at_ms: AtomicU64::new(0),
        master: Mutex::new(None),
        kill_tx,
        state_lock: Mutex::new(()),
        probe: Mutex::new(None),
    });
    grimoire
        .handles
        .write()
        .insert(key, Arc::downgrade(&handle));
    handle
}

fn pin_with_handle(grimoire: &Grimoire, name: &str, handle: Arc<ProcessHandle>) {
    grimoire.pins.write().push(PinnedRoot {
        name: ProcessName::new(name),
        preset: PresetName::new("default"),
        handle: Some(handle),
    });
}

fn edge_is_direct(grimoire: &Grimoire, owner: &str, target: &str) -> bool {
    let meta = grimoire
        .metadata(&ProcessName::new(owner))
        .expect("configured");
    meta.deps
        .lock()
        .iter()
        .find(|edge| {
            edge.handle()
                .is_some_and(|handle| handle.name.as_str() == target)
        })
        .expect("edge exists")
        .is_direct()
}

/// Verify the FOREST LAW: no directed cycle exists in the `Direct` subgraph.
fn assert_forest_law(grimoire: &Grimoire) {
    let names: Vec<ProcessName> = grimoire.metadata.read().keys().cloned().collect();
    let mut adj = std::collections::HashMap::<ProcessName, Vec<ProcessName>>::new();
    for name in &names {
        let meta = grimoire.metadata(name).expect("configured");
        let direct: Vec<ProcessName> = meta
            .deps
            .lock()
            .iter()
            .filter_map(|edge| edge.direct_handle().map(|h| h.name.clone()))
            .collect();
        adj.insert(name.clone(), direct);
    }
    for start in &names {
        let mut visited = BTreeSet::new();
        let mut stack: Vec<ProcessName> = adj.get(start).cloned().unwrap_or_default();
        while let Some(node) = stack.pop() {
            assert_ne!(
                &node, start,
                "forest law violated: strong Direct cycle reaches {start} again"
            );
            if visited.insert(node.clone())
                && let Some(next) = adj.get(&node)
            {
                stack.extend(next.iter().cloned());
            }
        }
    }
}

/// Snapshot of `(owner, target, is_direct)` across the whole grimoire for
/// idempotence / no-oscillation checks.
fn edge_snapshot(grimoire: &Grimoire) -> Vec<(String, String, bool)> {
    let mut out = Vec::new();
    let mut owners: Vec<ProcessName> = grimoire.metadata.read().keys().cloned().collect();
    owners.sort();
    for owner in owners {
        let meta = grimoire.metadata(&owner).expect("configured");
        for edge in meta.deps.lock().iter() {
            if let Some(target) = edge.handle() {
                out.push((owner.to_string(), target.name.to_string(), edge.is_direct()));
            }
        }
    }
    out
}

const THREE_CYCLE_YAML: &str = "
processes:
  - name: a
    cmd: /usr/bin/true
    depends_on: [b]
  - name: b
    cmd: /usr/bin/true
    depends_on: [c]
  - name: c
    cmd: /usr/bin/true
    depends_on: [a]
";

#[test]
fn register_edge_implements_the_corrected_wiring_rule() {
    let grimoire = grimoire_from_yaml(THREE_CYCLE_YAML);
    let handle = seat_handle(&grimoire, "b", State::Summoning);

    // 1. Constructed/claimed by us (even cyclic + Summoning) → Direct keep-alive.
    let owned = register_edge(Arc::clone(&handle), true, true);
    assert!(owned.is_direct(), "own-kick construction stays Direct");
    assert!(owned.is_cyclic);

    // 2. Cyclic + reused mid-Summoning → Cyclic(Weak) (the closing edge).
    let closing = register_edge(Arc::clone(&handle), false, true);
    assert!(!closing.is_direct(), "closing edge registers Weak");
    assert!(closing.is_cyclic);

    // 3. Non-cyclic + reused mid-Summoning (DAG race) → Direct.
    let dag_race = register_edge(Arc::clone(&handle), false, false);
    assert!(dag_race.is_direct(), "DAG races stay Direct");
    assert!(!dag_race.is_cyclic);

    // 4. Cyclic + reused PAST Summoning (Rising / Alive) → Direct.
    handle.state.send_replace(State::Alive);
    let past = register_edge(Arc::clone(&handle), false, true);
    assert!(past.is_direct(), "reuse past Summoning registers Direct");
    assert!(past.is_cyclic);
}

#[test]
fn projected_prune_follows_cuts_but_respects_pins_coholders_and_weak_promotions() {
    let g = grimoire_from_yaml(THREE_CYCLE_YAML);
    let a = seat_handle(&g, "a", State::Alive);
    let b = seat_handle(&g, "b", State::Alive);
    let c = seat_handle(&g, "c", State::Alive);
    pin_with_handle(&g, "a", a.clone());
    let catalog = g.metadata.read();
    let dropped = [(a.name.clone(), vec![])].into();
    let none = BTreeSet::new();
    let writers = [a.name.clone()].into();
    let retiring = || g.retiring(&catalog, &dropped, &writers, &none, &none);
    catalog[&a.name]
        .deps
        .lock()
        .push(DependencyEdge::direct(b.clone(), true));
    assert_eq!(retiring(), [b.name.clone()].into());
    assert!(
        g.retiring(&catalog, &dropped, &none, &none, &none)
            .is_empty()
    );
    catalog[&b.name]
        .deps
        .lock()
        .push(DependencyEdge::direct(c.clone(), true));
    assert_eq!(retiring(), [b.name.clone(), c.name.clone()].into());
    pin_with_handle(&g, "b", b.clone());
    assert!(retiring().is_empty());
    g.pins.write().pop();
    pin_with_handle(&g, "c", c.clone());
    assert_eq!(retiring(), [b.name.clone()].into());
    catalog[&c.name]
        .deps
        .lock()
        .push(DependencyEdge::direct(b.clone(), false));
    assert!(retiring().is_empty());
    *catalog[&c.name].deps.lock() = vec![DependencyEdge::cyclic(&b)];
    assert!(retiring().is_empty(), "restore promotes c's edge");
    let removed = [c.name.clone()].into();
    assert_eq!(
        g.retiring(&catalog, &dropped, &writers, &removed, &none),
        [b.name.clone(), c.name.clone()].into()
    );
    assert_eq!(
        g.retiring(
            &catalog,
            &dropped,
            &writers,
            &removed,
            &[b.name.clone()].into()
        ),
        removed
    );
}

#[test]
fn solely_held_counts_only_direct_edges() {
    let grimoire = grimoire_from_yaml(THREE_CYCLE_YAML);
    let ha = seat_handle(&grimoire, "a", State::Alive);
    let _hc = seat_handle(&grimoire, "c", State::Alive);

    // Only a Cyclic(Weak) edge from c → a: does NOT count as a hold.
    *grimoire
        .metadata(&ProcessName::new("c"))
        .unwrap()
        .deps
        .lock() = vec![DependencyEdge::cyclic(&ha)];
    assert!(
        grimoire.solely_held(&ProcessName::new("a"), &ProcessName::new("a")),
        "Cyclic(Weak) never keeps a handle alive structurally"
    );

    // Upgrade c → a to Direct: NOW it counts as a hold.
    *grimoire
        .metadata(&ProcessName::new("c"))
        .unwrap()
        .deps
        .lock() = vec![DependencyEdge::direct(Arc::clone(&ha), true)];
    assert!(
        !grimoire.solely_held(&ProcessName::new("a"), &ProcessName::new("a")),
        "Direct edge counts as a hold"
    );
}

#[test]
fn restore_promotes_weak_chains_transitively_to_fixpoint() {
    let yaml = "
processes:
  - name: c
    cmd: /usr/bin/true
    depends_on: [a]
  - name: a
    cmd: /usr/bin/true
    depends_on: [b]
  - name: b
    cmd: /usr/bin/true
    depends_on: [d]
  - name: d
    cmd: /usr/bin/true
    depends_on: [c]
";
    let grimoire = grimoire_from_yaml(yaml);
    let hc = seat_handle(&grimoire, "c", State::Alive);
    let ha = seat_handle(&grimoire, "a", State::Alive);
    let hb = seat_handle(&grimoire, "b", State::Alive);
    let hd = seat_handle(&grimoire, "d", State::Alive);

    // Pin c; c → a Direct; weak chain a → b (Weak) → d (Weak); d → c (Weak).
    pin_with_handle(&grimoire, "c", Arc::clone(&hc));
    *grimoire
        .metadata(&ProcessName::new("c"))
        .unwrap()
        .deps
        .lock() = vec![DependencyEdge::direct(Arc::clone(&ha), true)];
    *grimoire
        .metadata(&ProcessName::new("a"))
        .unwrap()
        .deps
        .lock() = vec![DependencyEdge::cyclic(&hb)];
    *grimoire
        .metadata(&ProcessName::new("b"))
        .unwrap()
        .deps
        .lock() = vec![DependencyEdge::cyclic(&hd)];
    *grimoire
        .metadata(&ProcessName::new("d"))
        .unwrap()
        .deps
        .lock() = vec![DependencyEdge::cyclic(&hc)];

    grimoire.restore_ownership();

    // Fixpoint promotes BOTH hops of the weak chain (a → b, b → d) while
    // keeping d → c weak (forest law).
    assert!(edge_is_direct(&grimoire, "c", "a"));
    assert!(edge_is_direct(&grimoire, "a", "b"));
    assert!(edge_is_direct(&grimoire, "b", "d"));
    assert!(!edge_is_direct(&grimoire, "d", "c"));
    assert_forest_law(&grimoire);

    // Idempotence: second restore changes nothing (no oscillation).
    let before = edge_snapshot(&grimoire);
    grimoire.restore_ownership();
    assert_eq!(edge_snapshot(&grimoire), before, "no oscillation");
}

#[test]
fn restore_demotes_redundant_cyclic_edges_but_preserves_dag_co_holds() {
    let yaml = "
processes:
  - name: x
    cmd: /usr/bin/true
    depends_on: [db]
  - name: y
    cmd: /usr/bin/true
    depends_on: [db]
  - name: db
    cmd: /usr/bin/true
";
    let grimoire = grimoire_from_yaml(yaml);
    let hx = seat_handle(&grimoire, "x", State::Alive);
    let hy = seat_handle(&grimoire, "y", State::Alive);
    let hdb = seat_handle(&grimoire, "db", State::Alive);

    pin_with_handle(&grimoire, "x", Arc::clone(&hx));
    pin_with_handle(&grimoire, "y", Arc::clone(&hy));
    *grimoire
        .metadata(&ProcessName::new("x"))
        .unwrap()
        .deps
        .lock() = vec![DependencyEdge::direct(Arc::clone(&hdb), false)];
    *grimoire
        .metadata(&ProcessName::new("y"))
        .unwrap()
        .deps
        .lock() = vec![DependencyEdge::direct(Arc::clone(&hdb), false)];

    grimoire.restore_ownership();

    // Non-cyclic DAG edges NEVER demote: DAG co-holds stay byte-for-byte.
    assert!(edge_is_direct(&grimoire, "x", "db"));
    assert!(edge_is_direct(&grimoire, "y", "db"));
    assert_forest_law(&grimoire);
}

#[test]
fn restore_rotates_ownership_cleanly_across_pin_handoffs() {
    let grimoire = grimoire_from_yaml(THREE_CYCLE_YAML);
    let ha = seat_handle(&grimoire, "a", State::Alive);
    let hb = seat_handle(&grimoire, "b", State::Alive);
    let hc = seat_handle(&grimoire, "c", State::Alive);

    // Initial steady state: pin → A → B → C strong, C → A weak.
    pin_with_handle(&grimoire, "a", Arc::clone(&ha));
    *grimoire
        .metadata(&ProcessName::new("a"))
        .unwrap()
        .deps
        .lock() = vec![DependencyEdge::direct(Arc::clone(&hb), true)];
    *grimoire
        .metadata(&ProcessName::new("b"))
        .unwrap()
        .deps
        .lock() = vec![DependencyEdge::direct(Arc::clone(&hc), true)];
    *grimoire
        .metadata(&ProcessName::new("c"))
        .unwrap()
        .deps
        .lock() = vec![DependencyEdge::cyclic(&ha)];

    // Step 1 — PINNED-SURVIVOR: pin B, unpin A (holding released across restore).
    pin_with_handle(&grimoire, "b", Arc::clone(&hb));
    grimoire.restore_ownership();
    assert!(
        !edge_is_direct(&grimoire, "a", "b"),
        "A→B demotes under pin B"
    );

    let released_a = grimoire.pins.write().remove(0);
    assert_eq!(released_a.name.as_str(), "a");
    grimoire.restore_ownership();
    drop(released_a);

    // End-state: B (pinned) → C (direct) → A (direct), A → B (weak).
    assert!(edge_is_direct(&grimoire, "b", "c"));
    assert!(edge_is_direct(&grimoire, "c", "a"));
    assert!(!edge_is_direct(&grimoire, "a", "b"));
    assert_forest_law(&grimoire);
    assert!(grimoire.is_pin_rooted(&ProcessName::new("a")));
    assert!(grimoire.is_pin_rooted(&ProcessName::new("b")));
    assert!(grimoire.is_pin_rooted(&ProcessName::new("c")));

    // Step 2 — THE ROTATION: pin C, unpin B.
    pin_with_handle(&grimoire, "c", Arc::clone(&hc));
    grimoire.restore_ownership();
    let released_b = grimoire.pins.write().remove(0);
    assert_eq!(released_b.name.as_str(), "b");
    grimoire.restore_ownership();
    drop(released_b);

    // End-state: pin → C → A → B strong, B → C weak.
    assert!(edge_is_direct(&grimoire, "c", "a"));
    assert!(edge_is_direct(&grimoire, "a", "b"));
    assert!(!edge_is_direct(&grimoire, "b", "c"));
    assert_forest_law(&grimoire);
    assert!(grimoire.is_pin_rooted(&ProcessName::new("a")));
    assert!(grimoire.is_pin_rooted(&ProcessName::new("b")));
    assert!(grimoire.is_pin_rooted(&ProcessName::new("c")));

    // Idempotence check.
    let snap = edge_snapshot(&grimoire);
    grimoire.restore_ownership();
    assert_eq!(edge_snapshot(&grimoire), snap);

    // Step 3 — Unpin last pin C: C becomes solely held (no strong cycle!).
    let released_c = grimoire.pins.write().remove(0);
    grimoire.restore_ownership();
    drop(released_c);
    assert!(
        grimoire.solely_held(&ProcessName::new("c"), &ProcessName::new("c")),
        "unpinning the last rotated pin frees C"
    );
    assert_forest_law(&grimoire);
}

#[test]
fn restore_breaks_a_pinless_strong_cycle_and_demotes_self_edges() {
    let grimoire = grimoire_from_yaml(THREE_CYCLE_YAML);
    let ha = seat_handle(&grimoire, "a", State::Alive);
    let hb = seat_handle(&grimoire, "b", State::Alive);
    let hc = seat_handle(&grimoire, "c", State::Alive);

    // Adversarial strong cycle with NO pins.
    *grimoire
        .metadata(&ProcessName::new("a"))
        .unwrap()
        .deps
        .lock() = vec![DependencyEdge::direct(Arc::clone(&hb), true)];
    *grimoire
        .metadata(&ProcessName::new("b"))
        .unwrap()
        .deps
        .lock() = vec![DependencyEdge::direct(Arc::clone(&hc), true)];
    *grimoire
        .metadata(&ProcessName::new("c"))
        .unwrap()
        .deps
        .lock() = vec![DependencyEdge::direct(Arc::clone(&ha), true)];

    grimoire.restore_ownership();
    assert_forest_law(&grimoire);

    // Self-dep A → A demotes unconditionally.
    let self_yaml = "
processes:
  - name: solo
    cmd: /usr/bin/true
    depends_on: [solo]
";
    let g_self = grimoire_from_yaml(self_yaml);
    let hs = seat_handle(&g_self, "solo", State::Alive);
    pin_with_handle(&g_self, "solo", Arc::clone(&hs));
    *g_self
        .metadata(&ProcessName::new("solo"))
        .unwrap()
        .deps
        .lock() = vec![DependencyEdge::direct(Arc::clone(&hs), true)];
    g_self.restore_ownership();
    assert!(
        !edge_is_direct(&g_self, "solo", "solo"),
        "self-edge must demote to Weak"
    );
    assert_forest_law(&g_self);
}
