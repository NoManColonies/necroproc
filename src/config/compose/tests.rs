//! The composer's laws, unit-pinned: the diamond composes once, a
//! cycle breaks free silently, nested includes anchor to their own
//! file, per-process paths anchor at the declaring file, the
//! visibility law's arms, the `$` refusal, a missing include naming
//! both parties, the root-only sections, duplicates naming the
//! PRIOR declaring file (process and preset, same-file and
//! cross-file), the category registries merging in walk order with
//! duplicates ignored, and the categories' usage law (same-file use
//! passes, a foreign file's category names both files, an undeclared
//! one refuses bare, empty-everything boots).

use std::path::Path;

use super::load;
use crate::config::normalize;
use crate::entity::CategoryName;
use crate::entity::PresetName;
use crate::entity::ProcessName;
use crate::error::config::ConfigError;

/// A fresh temp dir, its path returned. Tagged per test — the daemons
/// and ledgers never touch these.
fn temp_dir(tag: &str) -> std::path::PathBuf {
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "necroproc-compose-{tag}-{}-{seq}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn write(path: &Path, body: &str) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("nested dir");
    }
    std::fs::write(path, body).expect("write the file");
}

/// THE DIAMOND: root includes `a.yaml` and `b.yaml`; both include
/// `shared.yaml`. The shared file composes ONCE — its process is in
/// the map once, the composed set names four files, and both declared
/// edges to it stand (a dedup skip never hides a declaration).
#[test]
fn a_diamond_composes_once() {
    let dir = temp_dir("diamond");
    let root = dir.join("root.yaml");
    write(
        &root,
        "includes: [a.yaml, b.yaml]\nprocesses:\n  - name: root-proc\n    cmd: /bin/true\n",
    );
    write(
        &dir.join("a.yaml"),
        "includes: [shared.yaml]\nprocesses:\n  - name: a-proc\n    cmd: /bin/true\n",
    );
    write(
        &dir.join("b.yaml"),
        "includes: [shared.yaml]\nprocesses:\n  - name: b-proc\n    cmd: /bin/true\n",
    );
    write(
        &dir.join("shared.yaml"),
        "processes:\n  - name: shared-proc\n    cmd: /bin/true\n",
    );

    let loaded = load(&root).expect("the diamond composes");
    let composition = &loaded.composition;
    let paths = composition.paths();
    assert_eq!(paths.len(), 4, "root, a, b, shared — once: {paths:#?}");
    assert!(
        composition
            .files
            .contains_key(&ProcessName::new("shared-proc")),
        "the shared process is in the map exactly once"
    );
    let canonical_shared = paths
        .iter()
        .find(|path| path.ends_with("shared.yaml"))
        .expect("shared composed");
    let declared_of = |file: &str| {
        let file = paths
            .iter()
            .find(|path| path.ends_with(file))
            .expect("the file composed");
        composition.declared.get(file).expect("its declared edges")
    };
    assert!(
        declared_of("a.yaml").contains(canonical_shared),
        "a's declared edge to shared stands"
    );
    assert!(
        declared_of("b.yaml").contains(canonical_shared),
        "b's declared edge to shared stands — the dedup hid nothing"
    );
    assert_eq!(
        loaded.config.processes.len(),
        4,
        "every file's processes merged"
    );

    std::fs::remove_dir_all(&dir).ok();
}

/// THE CYCLE: root → a → b → a. The walk breaks free silently — every
/// file composes once, the composition is complete, and the visibility
/// closures still see through the cycle (b's declared edge to a
/// stands).
#[test]
fn a_cycle_breaks_free_silently() {
    let dir = temp_dir("cycle");
    let root = dir.join("root.yaml");
    write(
        &root,
        "includes: [a.yaml]\nprocesses:\n  - name: root-proc\n    cmd: /bin/true\n",
    );
    write(
        &dir.join("a.yaml"),
        "includes: [b.yaml]\nprocesses:\n  - name: a-proc\n    cmd: /bin/true\n",
    );
    write(
        &dir.join("b.yaml"),
        "includes: [a.yaml]\nprocesses:\n  - name: b-proc\n    cmd: /bin/true\n",
    );

    let loaded = load(&root).expect("the cycle breaks free");
    assert_eq!(loaded.composition.paths().len(), 3, "each file once");
    assert_eq!(loaded.config.processes.len(), 3, "the catalog is complete");

    std::fs::remove_dir_all(&dir).ok();
}

/// NESTED ANCHORING: an include's own relative includes resolve
/// against ITS directory, never the root's. `nested/inner.yaml`
/// declaring `leaf.yaml` reads `nested/leaf.yaml`.
#[test]
fn nested_relative_includes_anchor_to_their_own_file() {
    let dir = temp_dir("nested");
    let root = dir.join("root.yaml");
    write(&root, "includes: [nested/inner.yaml]\nprocesses: []\n");
    write(
        &dir.join("nested/inner.yaml"),
        "includes: [leaf.yaml]\nprocesses:\n  - name: leaf-proc\n    cmd: /bin/true\n",
    );
    write(
        &dir.join("nested/leaf.yaml"),
        "processes:\n  - name: nested-proc\n    cmd: /bin/true\n",
    );

    let loaded = load(&root).expect("the nested include anchors to its own dir");
    let paths = loaded.composition.paths();
    assert!(
        paths.iter().any(|path| path.ends_with("nested/leaf.yaml")),
        "leaf resolved beside INNER, not beside the root: {paths:#?}"
    );
    assert!(
        loaded
            .composition
            .files
            .contains_key(&ProcessName::new("nested-proc")),
        "the nested catalog composed"
    );

    std::fs::remove_dir_all(&dir).ok();
}

/// PER-PROCESS ANCHORING: a process's paths anchor against ITS
/// declaring file's dir. Two files, same relative `env_file` name —
/// each process carries its own. (The env_file here rides UNDECLARED
/// — carried raw, unchecked under 118's gate: the daemon's directory
/// is not a config fact; the `config_dir` asserts below are the
/// anchor's proof.)
#[test]
fn per_process_paths_anchor_to_the_declaring_file() {
    let dir = temp_dir("anchor");
    let root = dir.join("root.yaml");
    write(
        &root,
        "includes: [sub/inner.yaml]\nprocesses:\n  - name: rooty\n    cmd: /bin/true\n    env_file: ./vars.env\n",
    );
    write(
        &dir.join("sub/inner.yaml"),
        "processes:\n  - name: inny\n    cmd: /bin/true\n    env_file: ./vars.env\n",
    );
    write(&dir.join("vars.env"), "ROOT_VAR=1\n");
    write(&dir.join("sub/vars.env"), "INNER_VAR=1\n");

    let home = crate::util::paths::home_dir();
    let loaded =
        load(&root).expect("the config composes (the undeclared env_files entry rides unchecked)");
    let resolved = normalize(loaded, &home).expect("the anchors resolve per file");

    // Canonical expectations — the temp dir's symlinked prefix (`/var`
    // vs `/private/var` on macOS) never changes the law.
    let canonical_dir = std::fs::canonicalize(&dir).expect("canonical temp dir");

    let rooty =
        &resolved.processes[&ProcessName::new("rooty")].presets[&PresetName::new("default")];
    let inny = &resolved.processes[&ProcessName::new("inny")].presets[&PresetName::new("default")];
    assert_eq!(
        rooty.config_dir, canonical_dir,
        "the root process anchors at the root"
    );
    assert_eq!(
        inny.config_dir,
        canonical_dir.join("sub"),
        "the included process anchors at ITS declaring file's dir"
    );

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn conflicts_follow_the_declaring_files_includes() {
    let dir = temp_dir("conflicts");
    let root = dir.join("root.yaml");
    let front = dir.join("front.yaml");
    write(&root, "includes: [front.yaml, peer.yaml]\n");
    write(
        &dir.join("peer.yaml"),
        "processes: [{name: peer, cmd: x}]\n",
    );
    let body = "processes: [{name: app, presets: [{name: dev, cmd: x, conflict_with: [peer]}]}]\n";
    write(&front, body);
    let err = normalize(load(&root).unwrap(), &dir)
        .unwrap_err()
        .to_string();
    for word in [
        "conflict_with",
        "app (dev)",
        "peer",
        "front.yaml",
        "peer.yaml",
    ] {
        assert!(err.contains(word), "{err}");
    }
    write(&front, &format!("includes: [peer.yaml]\n{body}"));
    normalize(load(&root).unwrap(), &dir).unwrap();
    std::fs::remove_dir_all(dir).unwrap();
}

/// THE VISIBILITY LAW'S ARMS over one composed world:
/// - root → anything composed: fine (the root's closure is everything).
/// - include → include THROUGH nesting: fine.
/// - include → a process it cannot see: refused, both absolute paths
///   named.
/// - a dep declared nowhere: the existing UnknownDependency verdict,
///   unchanged.
#[test]
fn the_visibility_laws_arms() {
    let dir = temp_dir("visible");
    let root = dir.join("root.yaml");
    write(
        &root,
        "includes: [front.yaml]\nprocesses:\n  - name: front-door\n    cmd: /bin/true\n    depends_on: [back-door, mid-door]\n",
    );
    write(
        &dir.join("front.yaml"),
        "includes: [deep/mid.yaml]\nprocesses:\n  - name: mid-door\n    cmd: /bin/true\n    depends_on: [back-door]\n",
    );
    write(
        &dir.join("deep/mid.yaml"),
        "processes:\n  - name: back-door\n    cmd: /bin/true\n",
    );

    let home = crate::util::paths::home_dir();
    let loaded = load(&root).expect("composes");
    let resolved = normalize(loaded, &home)
        .expect("root sees everything; front sees mid through its own nesting");

    // THE HIDDEN EDGE: a NEW process in front depends on a process
    // that only lives in a file front does NOT include (deep's
    // sibling world) — refused, both files named.
    write(
        &dir.join("front.yaml"),
        "includes: [deep/mid.yaml]\nprocesses:\n  - name: mid-door\n    cmd: /bin/true\n    depends_on: [stray-door]\n",
    );
    write(
        &dir.join("deep/stray.yaml"),
        "processes:\n  - name: stray-door\n    cmd: /bin/true\n",
    );
    write(
        &root,
        "includes: [front.yaml, deep/stray.yaml]\nprocesses:\n  - name: front-door\n    cmd: /bin/true\n    depends_on: [back-door, mid-door]\n",
    );
    let loaded = load(&root).expect("composes");
    let err = normalize(loaded, &home).expect_err("the hidden edge refuses");
    match &err {
        ConfigError::HiddenDependency { edge, .. } => {
            assert_eq!(edge.process.as_str(), "mid-door");
            assert_eq!(edge.dep.as_str(), "stray-door");
            assert!(
                edge.file.ends_with("front.yaml"),
                "the declaring file: {:?}",
                edge.file
            );
            assert!(
                edge.dep_file.ends_with("stray.yaml"),
                "the dependency's file: {:?}",
                edge.dep_file
            );
        }
        other => panic!("the visibility verdict: {other:?}"),
    }
    let words = err.to_string();
    assert!(
        words.contains("not visible from"),
        "the verdict speaks the law: {words}"
    );
    assert!(!resolved.processes.is_empty(), "the earlier world resolved");

    // THE UNDECLARED DEP: the existing verdict, unchanged.
    write(
        &root,
        "processes:\n  - name: lonely\n    cmd: /bin/true\n    depends_on: [ghost]\n",
    );
    let loaded = load(&root).expect("composes");
    let err = normalize(loaded, &home).expect_err("the undeclared dep refuses");
    assert!(
        matches!(err, ConfigError::UnknownDependency { .. }),
        "existence is still check_dependencies' verdict: {err:?}"
    );

    std::fs::remove_dir_all(&dir).ok();
}

/// THE DOT-DOT ARM: an include written through a parent step
/// (`../shared/x.yaml`) records its edge in the canonical vocabulary —
/// the same stroke the visit itself speaks — so the reached file's
/// declarations are VISIBLE (a legal edge composes) and the closure
/// walks THROUGH it (its own includes' processes visible too), while a
/// dep in a `..`-reached file that is NOT included still refuses. (The
/// live-config bug: the recorded edge kept its literal `..` while the
/// files map spoke canonical — membership missed and a legal edge was
/// refused as invisible.)
#[test]
fn a_dot_dot_include_sees_its_declarations() {
    let dir = temp_dir("dotdot");
    write(
        &dir.join("luminous/a.yaml"),
        "includes: [../shared/db.yaml]\nprocesses:\n  - name: a-proc\n    cmd: /bin/true\n    depends_on: [db-proc, extra-proc]\n",
    );
    write(
        &dir.join("shared/db.yaml"),
        "includes: [extra.yaml]\nprocesses:\n  - name: db-proc\n    cmd: /bin/true\n",
    );
    write(
        &dir.join("shared/extra.yaml"),
        "processes:\n  - name: extra-proc\n    cmd: /bin/true\n",
    );
    write(
        &dir.join("shared/stray.yaml"),
        "processes:\n  - name: stray-proc\n    cmd: /bin/true\n",
    );
    let root = dir.join("root.yaml");
    // The ROOT carries stray.yaml too — the dep must EXIST in the
    // catalog (check_dependencies bites first) while a.yaml still
    // cannot see it; otherwise the refusal is existence's, not the
    // visibility law's.
    write(
        &root,
        "includes: [luminous/a.yaml, shared/stray.yaml]\nprocesses:\n  - name: root-proc\n    cmd: /bin/true\n",
    );

    // DIRECT and THROUGH-the-closure: both edges a-proc names are
    // declared in files its `..`-written include reaches.
    let home = crate::util::paths::home_dir();
    let loaded = load(&root).expect("composes");
    normalize(loaded, &home)
        .expect("a `..`-written include's declarations are visible, near and nested");

    // STILL BITES: a dep in a `..`-reached file a does NOT include.
    write(
        &dir.join("luminous/a.yaml"),
        "includes: [../shared/db.yaml]\nprocesses:\n  - name: a-proc\n    cmd: /bin/true\n    depends_on: [stray-proc]\n",
    );
    let loaded = load(&root).expect("composes");
    let err = normalize(loaded, &home).expect_err("the stray `..`-reached dep refuses");
    match &err {
        ConfigError::HiddenDependency { edge, .. } => {
            assert_eq!(edge.dep.as_str(), "stray-proc");
            assert!(
                edge.dep_file.ends_with("stray.yaml"),
                "the dependency's file: {:?}",
                edge.dep_file
            );
        }
        other => panic!("the visibility verdict: {other:?}"),
    }

    std::fs::remove_dir_all(&dir).ok();
}

/// THE `$` REFUSAL: includes are literal paths — no env expansion.
#[test]
fn a_var_include_refuses() {
    let dir = temp_dir("var");
    let root = dir.join("root.yaml");
    write(
        &root,
        "includes: [$NECRO9_LIBS/extra.yaml]\nprocesses: []\n",
    );

    let err = load(&root).expect_err("the $ include refuses");
    assert!(matches!(err, ConfigError::IncludeVar { .. }), "{err:?}");
    let words = err.to_string();
    assert!(
        words.contains("literal") && words.contains(root.file_name().unwrap().to_str().unwrap()),
        "the verdict names the declarer and the law: {words}"
    );

    std::fs::remove_dir_all(&dir).ok();
}

/// A MISSING INCLUDE: the read error names includer and included.
#[test]
fn a_missing_include_names_both_parties() {
    let dir = temp_dir("missing");
    let root = dir.join("root.yaml");
    write(&root, "includes: [ghost.yaml]\nprocesses: []\n");

    let err = load(&root).expect_err("the missing include refuses");
    match &err {
        ConfigError::IncludeRead { includer, path, .. } => {
            assert!(includer.ends_with("root.yaml"), "{includer:?}");
            assert!(path.ends_with("ghost.yaml"), "{path:?}");
        }
        other => panic!("the read verdict: {other:?}"),
    }

    std::fs::remove_dir_all(&dir).ok();
}

/// THE ROOT-ONLY SECTIONS: an included file declaring `server` or
/// `ui` refuses, the file named — a socket hidden in an include would
/// make the daemon invisible to the client's discovery peek.
#[test]
fn an_included_server_or_ui_section_refuses() {
    let dir = temp_dir("root-only");
    let root = dir.join("root.yaml");
    write(&root, "includes: [hider.yaml]\nprocesses: []\n");
    write(
        &dir.join("hider.yaml"),
        "server:\n  rows: 24\n  cols: 80\nprocesses: []\n",
    );
    let err = load(&root).expect_err("the hidden server refuses");
    match &err {
        ConfigError::RootOnlySection { file, section, .. } => {
            assert_eq!(*section, "server");
            assert!(file.ends_with("hider.yaml"), "{file:?}");
        }
        other => panic!("the root-only verdict: {other:?}"),
    }

    write(
        &dir.join("hider.yaml"),
        "ui:\n  glyphs: ascii\nprocesses: []\n",
    );
    let err = load(&root).expect_err("the hidden ui refuses");
    match &err {
        ConfigError::RootOnlySection { file, section, .. } => {
            assert_eq!(*section, "ui");
            assert!(file.ends_with("hider.yaml"), "{file:?}");
        }
        other => panic!("the root-only verdict: {other:?}"),
    }

    std::fs::remove_dir_all(&dir).ok();
}

/// DUPLICATE PROCESSES name the PRIOR declaring file — the same-file
/// arm (the local file itself) and the cross-file arm (the map's
/// file).
#[test]
fn duplicate_processes_name_the_prior_declaring_file() {
    let dir = temp_dir("dup-process");
    let root = dir.join("root.yaml");

    // THE SAME-FILE ARM.
    write(
        &root,
        "processes:\n  - name: twice\n    cmd: /bin/true\n  - name: twice\n    cmd: /bin/false\n",
    );
    let err = load(&root).expect_err("the same-file duplicate refuses");
    match &err {
        ConfigError::DuplicateProcess { name, file, .. } => {
            assert_eq!(name.as_str(), "twice");
            assert!(
                file.ends_with("root.yaml"),
                "the local file itself: {file:?}"
            );
        }
        other => panic!("the duplicate verdict: {other:?}"),
    }

    // THE CROSS-FILE ARM.
    write(
        &root,
        "includes: [holder.yaml]\nprocesses:\n  - name: twice\n    cmd: /bin/true\n",
    );
    write(
        &dir.join("holder.yaml"),
        "processes:\n  - name: twice\n    cmd: /bin/false\n",
    );
    let err = match load(&root) {
        Err(err) => err,
        Ok(_) => panic!("the cross-file duplicate refuses"),
    };
    match &err {
        ConfigError::DuplicateProcess { name, file, .. } => {
            assert_eq!(name.as_str(), "twice");
            // The PRIOR declaring file: the ROOT declared it first
            // (the walk is pre-order), so the refusal names the root.
            assert!(file.ends_with("root.yaml"), "the map's file: {file:?}");
        }
        other => panic!("the duplicate verdict: {other:?}"),
    }
    let words = err.to_string();
    assert!(
        words.contains("is already defined in"),
        "the verdict names the prior file: {words}"
    );

    std::fs::remove_dir_all(&dir).ok();
}

/// DUPLICATE PRESETS name the file too — presets are per-process,
/// per-file vocabulary; there is no cross-file preset import.
#[test]
fn duplicate_presets_name_the_declaring_file() {
    let dir = temp_dir("dup-preset");
    let root = dir.join("root.yaml");
    write(
        &root,
        "processes:\n  - name: api\n    presets:\n      - name: same\n        cmd: /bin/true\n      - name: same\n        cmd: /bin/false\n",
    );

    let err = load(&root).expect_err("the duplicate preset refuses");
    match &err {
        ConfigError::DuplicatePreset {
            process,
            preset,
            file,
            ..
        } => {
            assert_eq!(process.as_str(), "api");
            assert_eq!(preset.as_str(), "same");
            assert!(file.ends_with("root.yaml"), "{file:?}");
        }
        other => panic!("the duplicate verdict: {other:?}"),
    }
    assert!(
        err.to_string().contains("is already defined in"),
        "the same vocabulary as the process law: {err}"
    );

    std::fs::remove_dir_all(&dir).ok();
}

/// THE MERGE: the per-file registries union in WALK order, each list
/// in declaration order, a repeated category IGNORED — the first
/// declaration keeps its seat (categories are labels: twice declared
/// is once declared — unlike processes and presets, which refuse).
#[test]
fn the_category_registries_merge_in_walk_order_and_duplicates_yield() {
    let dir = temp_dir("cat-merge");
    let root = dir.join("root.yaml");
    write(
        &root,
        "includes: [a.yaml, b.yaml]\ncategories: [alpha, beta]\nprocesses:\n  - name: root-keeper\n    cmd: /bin/true\n",
    );
    write(
        &dir.join("a.yaml"),
        "categories: [beta, gamma]\nprocesses:\n  - name: a-keeper\n    cmd: /bin/true\n",
    );
    write(
        &dir.join("b.yaml"),
        "categories: [gamma, delta]\nprocesses:\n  - name: b-keeper\n    cmd: /bin/true\n",
    );

    let loaded = load(&root).expect("composes");
    let registry = &loaded.composition.category_registry;
    assert_eq!(
        registry,
        &[
            CategoryName::new("alpha"),
            CategoryName::new("beta"),
            CategoryName::new("gamma"),
            CategoryName::new("delta"),
        ],
        "walk order unions; beta's second seat (a) and gamma's (b) yield to the first"
    );
    // The per-file lists keep their own declaration order.
    let a_file = loaded.composition.files[&ProcessName::new("a-keeper")].clone();
    assert_eq!(
        &loaded.composition.categories[&a_file],
        &[CategoryName::new("beta"), CategoryName::new("gamma"),],
        "each file's registry is its own, declaration order"
    );

    std::fs::remove_dir_all(&dir).ok();
}

/// THE USAGE LAW'S PASSING ARM: a process joins categories its OWN
/// file declares — the resolve carries the memberships in
/// declaration order (not the registry's), and the merged registry
/// rides the grimoire. Metadata only — the spawn facts are
/// untouched.
#[test]
fn a_process_joins_its_own_files_categories() {
    let dir = temp_dir("cat-own");
    let root = dir.join("root.yaml");
    write(
        &root,
        "categories: [batch, web]\nprocesses:\n  - name: api\n    cmd: /bin/true\n    categories: [web, batch]\n",
    );

    let home = crate::util::paths::home_dir();
    let resolved = normalize(load(&root).expect("composes"), &home).expect("own file's registry");
    let api = &resolved.processes[&ProcessName::new("api")];
    assert_eq!(
        api.categories,
        vec![CategoryName::new("web"), CategoryName::new("batch")],
        "memberships carry in DECLARATION order, not the registry's"
    );
    assert_eq!(
        resolved.categories,
        vec![CategoryName::new("batch"), CategoryName::new("web")],
        "the merged registry rides the grimoire in declaration order"
    );

    std::fs::remove_dir_all(&dir).ok();
}

/// THE USAGE LAW'S REFUSAL: a process naming another file's category
/// refuses — categories are each file's LOCAL vocabulary, no
/// cross-import even through `includes` (stricter than the
/// dependency visibility law's closure). The verdict names the
/// process, the category, the process's own file — and the foreign
/// file where the category lives.
#[test]
fn a_foreign_files_category_refuses_and_names_both_files() {
    let dir = temp_dir("cat-foreign");
    let root = dir.join("root.yaml");
    write(
        &root,
        "includes: [front.yaml]\ncategories: [batch]\nprocesses:\n  - name: root-keeper\n    cmd: /bin/true\n    categories: [batch]\n",
    );
    write(
        &dir.join("front.yaml"),
        "processes:\n  - name: front-keeper\n    cmd: /bin/true\n    categories: [batch]\n",
    );

    let home = crate::util::paths::home_dir();
    let err =
        normalize(load(&root).expect("composes"), &home).expect_err("the foreign category refuses");
    match &err {
        ConfigError::ForeignCategory { edge, .. } => {
            assert_eq!(edge.process.as_str(), "front-keeper");
            assert_eq!(edge.category.as_str(), "batch");
            assert!(
                edge.file.ends_with("front.yaml"),
                "the process's OWN file: {:?}",
                edge.file
            );
            assert!(
                edge.home
                    .as_ref()
                    .expect("the home is found")
                    .ends_with("root.yaml"),
                "the category's home: {:?}",
                edge.home
            );
        }
        other => panic!("the usage verdict: {other:?}"),
    }
    let words = err.to_string();
    assert!(
        words.contains("not declared in") && words.contains("it is declared in"),
        "both files named, the law spoken: {words}"
    );

    std::fs::remove_dir_all(&dir).ok();
}

/// THE USAGE LAW'S BARE REFUSAL: a category declared NOWHERE refuses
/// with the same verdict minus the home pointer — the suffix silent.
#[test]
fn an_undeclared_category_refuses_without_a_home() {
    let dir = temp_dir("cat-ghost");
    let root = dir.join("root.yaml");
    write(
        &root,
        "processes:\n  - name: lonely\n    cmd: /bin/true\n    categories: [ghost]\n",
    );

    let home = crate::util::paths::home_dir();
    let err = normalize(load(&root).expect("composes"), &home)
        .expect_err("the undeclared category refuses");
    match &err {
        ConfigError::ForeignCategory { edge, .. } => {
            assert_eq!(edge.process.as_str(), "lonely");
            assert_eq!(edge.category.as_str(), "ghost");
            assert!(edge.home.is_none(), "nowhere to point: {:?}", edge.home);
        }
        other => panic!("the usage verdict: {other:?}"),
    }
    assert!(
        !err.to_string().contains("it is declared in"),
        "no home, no pointer: {err}"
    );

    std::fs::remove_dir_all(&dir).ok();
}

/// EMPTY EVERYTHING BOOTS: no registry, no memberships, anywhere —
/// the empty registry resolves, the processes carry empty lists.
#[test]
fn an_empty_registry_boots_and_empty_memberships_resolve() {
    let dir = temp_dir("cat-empty");
    let root = dir.join("root.yaml");
    write(
        &root,
        "includes: [deep/leaf.yaml]\nprocesses:\n  - name: bare\n    cmd: /bin/true\n",
    );
    write(
        &dir.join("deep/leaf.yaml"),
        "processes:\n  - name: leafy\n    cmd: /bin/true\n",
    );

    let home = crate::util::paths::home_dir();
    let resolved = normalize(load(&root).expect("composes"), &home).expect("empty boots");
    assert!(resolved.categories.is_empty(), "no labels anywhere");
    for (name, node) in &resolved.processes {
        assert!(
            node.categories.is_empty(),
            "{name} carries no memberships: {:?}",
            node.categories
        );
    }

    std::fs::remove_dir_all(&dir).ok();
}

// ---- the stdout pipe's config-load law ----
// `stdout_piped_to` names where a hook's captured stdout goes; the
// deprecated alias reads; co-existence refuses; the postmortem `stdin`
// voice refuses at normalize.

fn pre_spawn_voice(path: &std::path::Path) -> crate::entity::StdoutPipe {
    let loaded = load(path).expect("composes");
    let process = loaded.config.processes.first().expect("one process");
    let hook = process.pre_spawn.first().expect("one hook");
    hook.stdout_piped_to
}

/// THE DEFAULT: a hook that names no pipe speaks `screen` — today's
/// plain script, byte-for-byte.
#[test]
fn a_hook_without_a_pipe_reads_screen() {
    let dir = temp_dir("pipe-default");
    let root = dir.join("root.yaml");
    write(
        &root,
        "processes:\n  - name: piped\n    cmd: /bin/true\n    pre_spawn:\n      - cmd: /bin/sh\n        args: [-c, \"echo hi\"]\n",
    );
    assert_eq!(
        pre_spawn_voice(&root),
        crate::entity::StdoutPipe::Screen,
        "the default voice is the screen"
    );
    std::fs::remove_dir_all(&dir).ok();
}

/// THE ALIAS: the old key reads exactly as the new voice — either
/// value, translated.
#[test]
fn the_deprecated_alias_reads_as_the_new_voices() {
    let dir = temp_dir("pipe-alias");
    let root = dir.join("root.yaml");
    write(
        &root,
        "processes:\n  - name: piped\n    cmd: /bin/true\n    pre_spawn:\n      - cmd: /bin/sh\n        args: [-c, \"echo NECRO_A=1\"]\n        stdout_as_env_bequest: true\n",
    );
    assert_eq!(
        pre_spawn_voice(&root),
        crate::entity::StdoutPipe::EnvBequest,
        "the old true reads as env_bequest"
    );

    // The false: today's plain script, through the alias.
    write(
        &root,
        "processes:\n  - name: piped\n    cmd: /bin/true\n    pre_spawn:\n      - cmd: /bin/sh\n        args: [-c, \"echo hi\"]\n        stdout_as_env_bequest: false\n",
    );
    assert_eq!(
        pre_spawn_voice(&root),
        crate::entity::StdoutPipe::Screen,
        "the old false reads as screen"
    );
    std::fs::remove_dir_all(&dir).ok();
}

/// CO-EXISTENCE REFUSES: the old key (either value) beside the new
/// one is one setting written twice — the load refuses, naming the
/// collision.
#[test]
fn the_old_key_beside_the_new_refuses_the_config() {
    let dir = temp_dir("pipe-clash");
    let root = dir.join("root.yaml");
    write(
        &root,
        "processes:\n  - name: piped\n    cmd: /bin/true\n    pre_spawn:\n      - cmd: /bin/sh\n        args: [-c, \"echo X=1\"]\n        stdout_piped_to: screen\n        stdout_as_env_bequest: true\n",
    );
    let err = load(&root).expect_err("the co-existence refuses");
    let message = err.to_string();
    assert!(
        message.contains("stdout_piped_to") && message.contains("stdout_as_env_bequest"),
        "the refusal names both keys: {message}"
    );

    // The old key's false beside the new refuses just the same.
    write(
        &root,
        "processes:\n  - name: piped\n    cmd: /bin/true\n    pre_spawn:\n      - cmd: /bin/sh\n        args: [-c, \"echo X=1\"]\n        stdout_piped_to: env_bequest\n        stdout_as_env_bequest: false\n",
    );
    assert!(
        load(&root).is_err(),
        "either old value refuses beside the new"
    );
    std::fs::remove_dir_all(&dir).ok();
}

/// THE PIPING WALK BOUND: a postmortem hook with `stdin` refuses at
/// normalize — nothing follows a dead child. Pre-spawn keeps every
/// voice.
#[test]
fn a_postmortem_stdin_pipe_refuses_the_config() {
    let dir = temp_dir("pipe-postmortem");
    let root = dir.join("root.yaml");
    write(
        &root,
        "processes:\n  - name: piped\n    cmd: /bin/true\n    postmortem:\n      - cmd: /bin/sh\n        args: [-c, \"echo X=1\"]\n        stdout_piped_to: stdin\n",
    );
    let home = crate::util::paths::home_dir();
    let err = match load(&root) {
        Ok(loaded) => normalize(loaded, &home).expect_err("the postmortem stdin refuses"),
        Err(err) => err,
    };
    let message = err.to_string();
    assert!(
        message.contains("postmortem hook #1") && message.contains("stdin"),
        "the refusal names the walk, the hook, the voice: {message}"
    );

    // The same voice on a PRE-SPAWN hook loads fine (the walk bound is
    // the walk's, not the voice's).
    write(
        &root,
        "processes:\n  - name: piped\n    cmd: /bin/true\n    pre_spawn:\n      - cmd: /bin/sh\n        args: [-c, \"echo X=1\"]\n        stdout_piped_to: stdin\n",
    );
    let loaded = load(&root).expect("pre-spawn stdin composes");
    normalize(loaded, &home).expect("pre-spawn stdin normalizes");
    std::fs::remove_dir_all(&dir).ok();
}

/// THE GATE'S REFUSAL IS THE PARSE'S (134): a pattern the regex
/// engine refuses refuses the LOAD with the parse's own words — the
/// path, the pattern, the engine's words after them, the position —
/// never a normalize pass, never a new variant.
#[test]
fn a_broken_env_whitelist_pattern_refuses_the_load_as_the_parse() {
    let dir = temp_dir("filters-refusal");
    let root = dir.join("root.yaml");
    write(
        &root,
        "processes:\n  - name: gated\n    cmd: /bin/true\n    env_whitelist: ['APP_.*', 'foo(']\n",
    );
    let err = load(&root).expect_err("the broken pattern refuses the load");
    match &err {
        ConfigError::Parse { path, source, .. } => {
            assert_eq!(path, &root, "the parse's own path");
            let words = source.to_string();
            assert!(words.contains("`foo(`"), "the pattern named: {words}");
            assert!(
                words.contains("regex parse error"),
                "the engine's words ride after: {words}"
            );
            assert!(
                words.contains("line 1") || words.contains("column"),
                "the parse's own position: {words}"
            );
        }
        other => panic!("the refusal is the parse's: {other:?}"),
    }
    assert!(
        err.to_string().contains("could not parse config"),
        "the parse's own voice: {err}"
    );
    std::fs::remove_dir_all(&dir).ok();
}
