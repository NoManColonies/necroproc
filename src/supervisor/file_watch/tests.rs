//! The file watcher's tests: the tree's laws — the digest fold, the
//! cwd anchor, the batch's naming — over hand-built fixtures and
//! hand-built batches, NO kernel watcher (the config watcher's tests'
//! own shape; the E2Es prove the live watch).

use std::collections::BTreeMap;
use std::path::PathBuf;

use notify_debouncer_full::DebouncedEvent;
use notify_debouncer_full::notify::Event;
use notify_debouncer_full::notify::EventKind;

use super::Watched;
use super::file_kind_directory_on_disk;
use super::layers::resolve_watch;
use super::names;
use super::re_look;
use super::resolved_layers;
use super::touched;
use super::tree_digest;
use crate::config::EnvMap;
use crate::entity::PresetName;
use crate::entity::ProcessInstruction;
use crate::entity::ProcessName;
use crate::entity::WatchLayers;

/// A private temp tree, pid-suffixed (the config tests' own pattern),
/// cleared before the fixture builds it — a prior run's leak never
/// poisons a law.
fn temp_tree(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("necroproc-watch-{}-{}", name, std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp tree");
    dir
}

/// A hand-built settled batch naming one path (the config watcher
/// tests' own shape).
fn event_at(path: &std::path::Path) -> Vec<DebouncedEvent> {
    vec![DebouncedEvent {
        event: Event::new(EventKind::Other).add_path(path.to_path_buf()),
        time: std::time::Instant::now(),
    }]
}

/// A minimal instruction: the config dir, the declared cwd, the raw
/// watches of both layers, the env maps both levels carry — and the
/// SHAPE (120): the shorthand's walk or the preset's.
fn instruction(
    config_dir: &std::path::Path,
    cwd: Option<PathBuf>,
    process_watches: &[&str],
    preset_watches: &[&str],
    preset_env: &[(&str, &str)],
    implicit_default: bool,
) -> ProcessInstruction {
    ProcessInstruction {
        process: ProcessName::new("watchling"),
        preset: PresetName::new("default"),
        implicit_default,
        summary: None,
        description: None,
        cmd: "/usr/bin/true".to_string(),
        args: Vec::new(),
        cwd,
        config_dir: config_dir.to_path_buf(),
        env: crate::entity::EnvLayers {
            process_env_files: Vec::new(),
            process_env: EnvMap::default(),
            preset_env_files: Vec::new(),
            preset_env: preset_env
                .iter()
                .map(|(key, value)| (String::from(*key), String::from(*value)))
                .collect(),
            process_env_whitelist: None,
            preset_env_whitelist: None,
            process_strip_env_prefixes: Vec::new(),
            preset_strip_env_prefixes: Vec::new(),
        },
        depends_on: Vec::new(),
        deferred: false,
        stop_timeout: crate::entity::DEFAULT_STOP_TIMEOUT,
        conflict_with: Vec::new(),
        clear_on_start: false,
        preserve_scrollback: false,
        snapshot_file: None,
        pre_spawn: Vec::new(),
        postmortem: Vec::new(),
        before_init: Vec::new(),
        post_cleanup: Vec::new(),
        on_restart: Vec::new(),
        on_healthy: Vec::new(),
        secrets: Vec::new(),
        check: None,
        seals: Vec::new(),
        watches: WatchLayers {
            process: process_watches.iter().map(PathBuf::from).collect(),
            preset: preset_watches.iter().map(PathBuf::from).collect(),
        },
    }
}

/// THE KIND'S PROBE: an ABSOLUTE directory entry is a tree, an
/// absolute file is not, and a missing path takes a file's kind (then
/// watches nothing — the failure posture).
#[test]
fn a_directory_entry_is_a_tree_a_file_is_not() {
    let dir = temp_tree("kind");
    let tree_root = dir.join("root.d");
    let file = dir.join("plain.conf");
    std::fs::create_dir_all(&tree_root).expect("the tree root");
    std::fs::write(&file, "k=one\n").expect("the file");
    let mut watched = Vec::new();
    let cwd = dir.join("nowhere");
    let empty = BTreeMap::new();
    resolve_watch(&tree_root, &empty, &dir, &cwd, &mut watched);
    resolve_watch(&file, &empty, &dir, &cwd, &mut watched);
    resolve_watch(&dir.join("gone.conf"), &empty, &dir, &cwd, &mut watched);
    assert_eq!(watched.len(), 3, "every entry resolves: {watched:?}");
    assert!(
        watched[0].tree && watched[0].path == tree_root,
        "the absolute directory is a tree rooted at itself: {watched:?}"
    );
    assert!(
        !watched[1].tree && watched[1].path == file,
        "the absolute file is file-kind: {watched:?}"
    );
    assert!(
        !watched[2].tree,
        "a missing path takes a file's kind: {watched:?}"
    );
    std::fs::remove_dir_all(&dir).expect("clean the temp tree");
}

/// THE TREE'S DIGEST MOVES WITH THE SUBTREE: an edit three levels
/// down moves the number, and restoring the bytes returns it — a pure
/// function of the content.
#[test]
fn the_tree_digest_moves_for_an_edit_three_levels_down_and_returns_with_the_bytes() {
    let dir = temp_tree("digest-move");
    let leaf = dir.join("l1").join("l2").join("l3");
    std::fs::create_dir_all(&leaf).expect("the deep levels");
    std::fs::write(leaf.join("leaf.conf"), "v=one\n").expect("the leaf");
    let seed = tree_digest(&dir).expect("the root reads");
    std::fs::write(leaf.join("leaf.conf"), "v=two\n").expect("the edit");
    let edited = tree_digest(&dir).expect("the root reads");
    assert_ne!(
        seed, edited,
        "an edit three levels down moves the tree's digest"
    );
    std::fs::write(leaf.join("leaf.conf"), "v=one\n").expect("the restore");
    assert_eq!(
        tree_digest(&dir),
        Some(seed),
        "the restored bytes return the seed's number"
    );
    std::fs::remove_dir_all(&dir).expect("clean the temp tree");
}

/// THE NO-OP LAWS: a rewrite with identical bytes moves nothing, and
/// an EMPTY directory's coming or going moves nothing (directories
/// carry no content).
#[test]
fn a_no_op_rewrite_and_an_empty_directory_move_nothing() {
    let dir = temp_tree("digest-noop");
    std::fs::write(dir.join("a.conf"), "same=bytes\n").expect("the file");
    let seed = tree_digest(&dir).expect("the root reads");
    std::fs::write(dir.join("a.conf"), "same=bytes\n").expect("the no-op rewrite");
    assert_eq!(
        tree_digest(&dir),
        Some(seed),
        "a no-op rewrite moves nothing"
    );
    std::fs::create_dir_all(dir.join("empty")).expect("the empty directory");
    assert_eq!(
        tree_digest(&dir),
        Some(seed),
        "an empty directory's coming moves nothing"
    );
    std::fs::remove_dir_all(dir.join("empty")).expect("the empty directory goes");
    assert_eq!(
        tree_digest(&dir),
        Some(seed),
        "an empty directory's going moves nothing"
    );
    std::fs::remove_dir_all(&dir).expect("clean the temp tree");
}

/// A CHILD'S COMING OR GOING IS A CHANGE: a created file moves the
/// digest, a deleted file returns it to the seed.
#[test]
fn a_file_coming_or_going_moves_the_digest() {
    let dir = temp_tree("digest-child");
    std::fs::write(dir.join("a.conf"), "a=one\n").expect("the file");
    let seed = tree_digest(&dir).expect("the root reads");
    std::fs::write(dir.join("new.conf"), "new=one\n").expect("the child comes");
    let grown = tree_digest(&dir).expect("the root reads");
    assert_ne!(seed, grown, "a file coming moves the digest");
    std::fs::remove_file(dir.join("new.conf")).expect("the child leaves");
    assert_eq!(
        tree_digest(&dir),
        Some(seed),
        "a file going returns the digest to the seed"
    );
    std::fs::remove_dir_all(&dir).expect("clean the temp tree");
}

/// THE FOLD'S SHAPE: the same files created in opposite orders digest
/// EQUAL (sorted by name), and a RENAME of unchanged bytes moves the
/// number (the path from the root folds in).
#[test]
fn the_digest_is_order_free_and_folds_the_path() {
    let first = temp_tree("digest-order-a");
    let second = temp_tree("digest-order-b");
    std::fs::write(first.join("a.conf"), "a=one\n").expect("write a");
    std::fs::write(first.join("z.conf"), "z=one\n").expect("write z");
    std::fs::write(second.join("z.conf"), "z=one\n").expect("write z first");
    std::fs::write(second.join("a.conf"), "a=one\n").expect("write a second");
    let left = tree_digest(&first).expect("the root reads");
    let right = tree_digest(&second).expect("the root reads");
    assert_eq!(
        left, right,
        "opposite creation orders digest equal — the fold sorts"
    );
    std::fs::rename(first.join("a.conf"), first.join("m.conf")).expect("the rename");
    let renamed = tree_digest(&first).expect("the root reads");
    assert_ne!(
        left, renamed,
        "a rename of unchanged bytes moves the digest — the path folds in"
    );
    std::fs::remove_dir_all(&first).expect("clean the temp tree");
    std::fs::remove_dir_all(&second).expect("clean the temp tree");
}

/// THE SYMLINK IS A LEAF: re-pointing the link moves the digest while
/// the target's own edit does not, and no link is descended (no
/// cycles). A vanished root — and a root that became a file — read
/// `None`.
#[test]
fn a_symlink_is_a_leaf_and_a_vanished_root_reads_none() {
    let dir = temp_tree("digest-symlink");
    // The watched tree and the link's TARGETS live side by side — the
    // targets sit OUTSIDE the root, so their bytes can only reach the
    // fold through the link (which never descends).
    let root = dir.join("tree.d");
    let target_one = dir.join("real-one");
    let target_two = dir.join("real-two");
    std::fs::create_dir_all(&root).expect("the tree root");
    std::fs::create_dir_all(&target_one).expect("target one");
    std::fs::create_dir_all(&target_two).expect("target two");
    std::fs::write(target_one.join("data.conf"), "d=one\n").expect("the data");
    std::fs::write(target_two.join("data.conf"), "d=two\n").expect("the other data");
    std::os::unix::fs::symlink(&target_one, root.join("link")).expect("the link");
    let seed = tree_digest(&root).expect("the root reads");
    // THE RE-POINT: the link's own target path is its content.
    std::os::unix::fs::symlink(&target_two, root.join("link-new")).expect("the new link");
    std::fs::remove_file(root.join("link")).expect("drop the old link");
    std::fs::rename(root.join("link-new"), root.join("link")).expect("re-point");
    let repointed = tree_digest(&root).expect("the root reads");
    assert_ne!(seed, repointed, "a re-pointed link moves the digest");
    // THE TARGET'S EDIT: the link's bytes never speak for it.
    std::fs::write(target_two.join("data.conf"), "d=edited\n").expect("edit the target");
    assert_eq!(
        tree_digest(&root),
        Some(repointed),
        "the target's edit moves nothing — the link is a leaf"
    );
    // THE VANISHED ROOT and THE ROOT BECOME A FILE.
    let gone = tree_digest(&dir.join("nowhere"));
    assert_eq!(gone, None, "a missing root reads None");
    std::fs::write(dir.join("flat"), "not a directory\n").expect("a plain file");
    assert_eq!(
        tree_digest(&dir.join("flat")),
        None,
        "a root that became a file reads None"
    );
    std::fs::remove_dir_all(&dir).expect("clean the temp tree");
}

/// THE NAMING LAW over one settled batch: a tree is named by its root
/// ITSELF (the ITSELF bit set) and by any path UNDER it (a grandchild,
/// clear) — never by a prefix sibling, its parent, or an outside
/// path; a file keeps today's law (its own path, or the rename-over
/// landing with its name); two paths under two trees name BOTH, each
/// ONCE.
#[test]
fn a_batch_names_a_tree_by_ancestry_a_file_as_today_and_every_entry_once() {
    let dir = temp_tree("naming");
    let root = dir.join("tree.d");
    let deep = root.join("deep").join("er");
    std::fs::create_dir_all(&deep).expect("the deep levels");
    std::fs::write(deep.join("b.conf"), "b=one\n").expect("the leaf");
    let other = dir.join("other.d");
    std::fs::create_dir_all(&other).expect("the other tree");
    let plain = dir.join("plain.conf");
    std::fs::write(&plain, "p=one\n").expect("the plain file");
    let tree = Watched {
        path: root.clone(),
        tree: true,
        optional: false,
    };
    let second = Watched {
        path: other.clone(),
        tree: true,
        optional: false,
    };
    let file = Watched {
        path: plain.clone(),
        tree: false,
        optional: false,
    };
    let watched = [tree.clone(), second.clone(), file.clone()];

    let mut hits = touched(&event_at(&root), &watched);
    assert_eq!(hits.len(), 1, "the root names once: {hits:?}");
    assert!(
        hits[0].itself && hits[0].entry.path == root,
        "the root's own event carries the ITSELF bit: {hits:?}"
    );

    hits = touched(&event_at(&deep.join("b.conf")), &watched);
    assert_eq!(hits.len(), 1, "the grandchild names once: {hits:?}");
    assert!(
        !hits[0].itself && hits[0].entry.path == root,
        "a path under the root names the tree, clear bit: {hits:?}"
    );

    assert!(
        touched(&event_at(&dir.join("tree.dold").join("x.conf")), &watched).is_empty(),
        "a prefix sibling is component-wise outside the tree"
    );
    assert!(
        touched(&event_at(&dir), &watched).is_empty(),
        "the root's parent names nothing"
    );
    assert!(
        touched(&event_at(&PathBuf::from("/elsewhere/x.conf")), &watched).is_empty(),
        "an outside path names nothing"
    );

    // THE FILE'S OWN LAW, standing: its own path names it; a sibling
    // with another name does not.
    hits = touched(&event_at(&plain), &watched);
    assert_eq!(hits.len(), 1, "the file's own path names it: {hits:?}");
    assert!(
        hits[0].itself && hits[0].entry.path == plain,
        "the file's own event carries the bit: {hits:?}"
    );
    let rename_landing = dir.join("tmp.conf");
    std::fs::write(&rename_landing, "staging\n").expect("stage the rename target");
    let landing = names(&rename_landing, &file);
    std::fs::remove_file(&rename_landing).expect("drop the staging file");
    assert!(!landing, "a sibling with another name never names the file");

    // TWO PATHS UNDER TWO TREES: both named, EACH ONCE.
    let mut batch = event_at(&root.join("a.conf"));
    batch.extend(event_at(&other.join("b.conf")));
    let hits = touched(&batch, &watched);
    assert_eq!(hits.len(), 2, "two trees, two names, each once: {hits:?}");
    assert_eq!(hits[0].entry.path, root, "the first tree: {hits:?}");
    assert_eq!(hits[1].entry.path, other, "the second tree: {hits:?}");

    std::fs::remove_dir_all(&dir).expect("clean the temp tree");
}

/// THE RESCAN LOOK: a kernel overflow notice is answered by looking
/// at the disk — a changed file and a changed tree are both named and
/// both RECORDED, an unchanged third is not named, and a second look
/// with no further change names nothing.
#[tokio::test]
async fn a_rescan_notice_re_looks_the_whole_set() {
    let dir = temp_tree("rescan");
    let plain = dir.join("plain.conf");
    std::fs::write(&plain, "p=one\n").expect("the plain file");
    let tree_root = dir.join("tree.d");
    std::fs::create_dir_all(&tree_root).expect("the tree");
    std::fs::write(tree_root.join("leaf.conf"), "l=one\n").expect("the leaf");
    let still = dir.join("still.conf");
    std::fs::write(&still, "s=one\n").expect("the unchanged file");
    let watched = vec![
        Watched {
            path: plain.clone(),
            tree: false,
            optional: false,
        },
        Watched {
            path: tree_root.clone(),
            tree: true,
            optional: false,
        },
        Watched {
            path: still.clone(),
            tree: false,
            optional: false,
        },
    ];
    let mut seen = super::seed(&watched).await;

    std::fs::write(&plain, "p=two\n").expect("edit the plain file");
    std::fs::write(tree_root.join("leaf.conf"), "l=two\n").expect("edit the leaf");
    let moved = re_look(&watched, &mut seen).await;
    let named: Vec<PathBuf> = moved.iter().map(|entry| entry.path.clone()).collect();
    assert!(
        named.contains(&plain) && named.contains(&tree_root),
        "the changed file and the changed tree are both named: {named:?}"
    );
    assert!(
        !named.contains(&still),
        "the unchanged third is not named: {named:?}"
    );
    assert_eq!(
        seen.get(&plain).copied(),
        Some(super::digest_of(&plain)),
        "the file's new digest is recorded"
    );
    assert_eq!(
        seen.get(&tree_root).copied(),
        Some(tree_digest(&tree_root)),
        "the tree's new digest is recorded"
    );
    let second = re_look(&watched, &mut seen).await;
    assert!(
        second.is_empty(),
        "a second look with no further change names nothing: {second:?}"
    );
    std::fs::remove_dir_all(&dir).expect("clean the temp tree");
}

#[test]
fn seals_use_process_expansion_and_the_effective_cwd_without_joining_watches() {
    let dir = temp_tree("seal-layer");
    let mut body = instruction(
        &dir,
        Some("./work".into()),
        &[],
        &[],
        &[("FILE", "preset")],
        false,
    );
    body.seals = vec![
        "$FILE".into(),
        "~/sealed".into(),
        dir.join("absolute"),
        "${MISSING}".into(),
    ];
    let env = BTreeMap::from([("FILE".to_owned(), "process".to_owned())]);
    let paths = super::seal_paths(&body, &env, None).collect::<Vec<_>>();
    assert_eq!(
        paths,
        [
            dir.join("work/process"),
            crate::util::paths::home_dir().join("sealed"),
            dir.join("absolute")
        ]
    );
    assert!(resolved_layers(&body, &env, None).1.is_empty());
    std::fs::remove_dir_all(dir).unwrap();
}

/// THE ANCHOR (the amendment, both kinds): EVERY relative entry —
/// file and directory alike — anchors against THE SPAWNED PROCESS'S
/// CWD, `..`-free, rooted under the declared cwd; the config dir is
/// not consulted for a relative watches path any more.
#[test]
fn every_relative_entry_anchors_against_the_spawned_cwd() {
    let dir = temp_tree("anchor");
    let work = dir.join("work");
    let tree_root = work.join("conf.d");
    std::fs::create_dir_all(&tree_root).expect("the tree under the cwd");
    std::fs::write(tree_root.join("one.conf"), "o=one\n").expect("the leaf");
    std::fs::write(work.join("app.conf"), "a=one\n").expect("the file under the cwd");
    std::fs::write(dir.join("app.conf"), "a=beside\n").expect("the decoy beside the config");
    let instruction = instruction(
        &dir,
        Some(PathBuf::from("./work")),
        &["./conf.d", "./app.conf"],
        &[],
        &[],
        true,
    );
    let empty = BTreeMap::new();
    let (env_files, watches, declared) = resolved_layers(&instruction, &empty, None);
    assert!(env_files.is_empty(), "no env files declared: {env_files:?}");
    assert_eq!(
        declared.as_deref(),
        Some(work.as_path()),
        "the declared cwd resolves as the spawn plan resolves it: {declared:?}"
    );
    assert_eq!(watches.len(), 2, "both entries resolve: {watches:?}");
    assert!(
        watches[0].tree && watches[0].path == tree_root,
        "the relative directory roots under the cwd, `..`-free: {watches:?}"
    );
    assert!(
        !watches[1].tree && watches[1].path == work.join("app.conf"),
        "the relative FILE anchors under the cwd too — never beside \
         the config: {watches:?}"
    );
    std::fs::remove_dir_all(&dir).expect("clean the temp tree");
}

/// THE DAEMON'S DIRECTORY IS NO ANCHOR'S FALLBACK (121's inversion of
/// 118's inherited base): an UNDECLARED cwd anchors nothing at the
/// daemon's own directory — the daemon_cwd handed in (the walk's
/// `DAEMON_PWD`) is heard by nothing here: the relative entry anchors
/// at the chain's `PWD` (the config dir, where it is missing —
/// file-kind), never under the daemon's home, and the walk's
/// effective cwd says so.
#[test]
fn the_daemon_s_directory_is_no_anchors_fallback() {
    let dir = temp_tree("no-fallback");
    let base = dir.join("daemon-home");
    let tree_root = base.join("conf.d");
    std::fs::create_dir_all(&tree_root).expect("the tree under the daemon's home");
    let instruction = instruction(&dir, None, &["./conf.d"], &[], &[], true);
    let empty = BTreeMap::new();
    let (_, watches, effective) = resolved_layers(&instruction, &empty, Some(&base));
    assert_eq!(
        effective.as_deref(),
        Some(dir.as_path()),
        "the effective cwd is the chain's `PWD` — the config dir, \
         never the daemon's: {effective:?}"
    );
    assert_eq!(watches.len(), 1, "the entry still resolves: {watches:?}");
    assert!(
        watches[0].path == dir.join("conf.d") && !watches[0].tree,
        "the entry anchored at the config dir — missing there, \
         file-kind — the daemon's own directory unheard: {watches:?}"
    );
    std::fs::remove_dir_all(&dir).expect("clean the temp tree");
}

/// THE UNDECLARED CWD ANCHORS WATCHES AT `PWD` (121, rule 4): the
/// chain opens with `PWD` at the declaring config's directory — a
/// cwd-less process's relative watches entries root THERE, tree and
/// file alike; the walk's effective cwd slot says so.
#[test]
fn an_undeclared_cwd_anchors_watches_at_pwd() {
    let dir = temp_tree("pwd-anchor");
    let tree_root = dir.join("conf.d");
    std::fs::create_dir_all(&tree_root).expect("the tree beside the config");
    std::fs::write(dir.join("app.conf"), "a=one\n").expect("the file beside the config");
    let instruction = instruction(&dir, None, &["./conf.d", "./app.conf"], &[], &[], true);
    let empty = BTreeMap::new();
    let (_, watches, effective) = resolved_layers(&instruction, &empty, None);
    assert_eq!(
        effective.as_deref(),
        Some(dir.as_path()),
        "the walk's effective cwd is the opening's `PWD` — the config dir: {effective:?}"
    );
    assert_eq!(watches.len(), 2, "both entries resolve: {watches:?}");
    assert!(
        watches[0].tree && watches[0].path == tree_root,
        "the tree roots at the config dir: {watches:?}"
    );
    assert!(
        !watches[1].tree && watches[1].path == dir.join("app.conf"),
        "the file roots at the config dir: {watches:?}"
    );
    std::fs::remove_dir_all(&dir).expect("clean the temp tree");
}

/// THE PRESET CWD FOLLOWS THE PROCESS MAP, AS AT SPAWN (120's Law 3):
/// the process `env` map opens the walk, the `cwd` expands against it
/// — a `$PRESET_DIR` defined THERE names the cwd, exactly as the
/// spawn plan resolves it.
#[test]
fn the_preset_cwd_follows_the_process_map_as_at_spawn() {
    let dir = temp_tree("cwd-order");
    let resolved_dir = dir.join("preset-home");
    let tree_root = resolved_dir.join("work").join("conf.d");
    std::fs::create_dir_all(&tree_root).expect("the tree under the resolved cwd");
    let mut instruction = instruction(
        &dir,
        Some(PathBuf::from("$PRESET_DIR/work")),
        &["./conf.d"],
        &[],
        &[],
        false,
    );
    instruction
        .env
        .process_env
        .set("PRESET_DIR", resolved_dir.to_string_lossy().as_ref());
    let empty = BTreeMap::new();
    let (_, watches, declared) = resolved_layers(&instruction, &empty, None);
    assert_eq!(
        declared.as_deref(),
        Some(resolved_dir.join("work").as_path()),
        "the cwd expands against the process map, anchored clean: {declared:?}"
    );
    assert_eq!(watches.len(), 1, "the entry resolves: {watches:?}");
    assert!(
        watches[0].tree && watches[0].path == tree_root,
        "the tree roots under the resolved directory: {watches:?}"
    );
    std::fs::remove_dir_all(&dir).expect("clean the temp tree");
}

/// THE CWD ANCHOR HOLDS WHEN THE NAME SITS BESIDE THE CONFIG: a
/// relative directory with none under the declared cwd resolves —
/// like every relative entry — under the CWD (missing there,
/// file-kind), never beside the config; the GUARD answers true only
/// for a hand-built file-kind entry naming a real directory, never
/// for a real file.
#[test]
fn a_relative_entry_anchors_under_the_cwd_even_when_the_name_sits_beside_the_config() {
    let dir = temp_tree("refusal");
    let work = dir.join("work");
    std::fs::create_dir_all(&work).expect("the cwd holds no conf.d");
    let beside = dir.join("conf.d");
    std::fs::create_dir_all(&beside).expect("the directory beside the config");
    std::fs::write(beside.join("x.conf"), "x=one\n").expect("its content");
    let instruction = instruction(
        &dir,
        Some(PathBuf::from("./work")),
        &["./conf.d"],
        &[],
        &[],
        true,
    );
    let empty = BTreeMap::new();
    let (_, watches, _) = resolved_layers(&instruction, &empty, None);
    assert_eq!(watches.len(), 1, "the entry resolves: {watches:?}");
    assert!(
        !watches[0].tree && watches[0].path == work.join("conf.d"),
        "the entry lands under the CWD — missing there, file-kind — \
         never beside the config: {watches:?}"
    );
    assert!(
        !file_kind_directory_on_disk(&watches[0]),
        "a missing path is the failure posture, not the guard's case"
    );
    // THE GUARD'S OWN LAW: whatever puts a file's kind on a real
    // directory is refused; a real file never is.
    let real_directory = Watched {
        path: beside.clone(),
        tree: false,
        optional: false,
    };
    assert!(
        file_kind_directory_on_disk(&real_directory),
        "a file-kind on a real directory answers true"
    );
    let real_file = Watched {
        path: beside.join("x.conf"),
        tree: false,
        optional: false,
    };
    assert!(
        !file_kind_directory_on_disk(&real_file),
        "a real file answers false"
    );
    std::fs::remove_dir_all(&dir).expect("clean the temp tree");
}

/// THE ONE EXCUSE AT THE WATCH (119): a missing OPTIONAL entry does
/// not stop the walk — both entries are collected, the later one's
/// contents joining the agg (the spawn skips the absent file the same
/// way), and the optional posture rides the pair.
#[test]
fn the_watchers_walk_continues_past_a_missing_optional_entry_naming_it() {
    let dir = temp_tree("optional-walk");
    std::fs::write(dir.join("real.env"), "FROM_REAL=loaded\n").expect("the real file");
    let mut instruction = instruction(&dir, Some(PathBuf::from(".")), &[], &[], &[], true);
    instruction.env.process_env_files = vec![
        crate::config::EnvFile::Spec {
            path: PathBuf::from("./ghosts.env"),
            optional: true,
            prefix: String::new(),
        },
        crate::config::EnvFile::Path(PathBuf::from("./real.env")),
    ];
    let empty = BTreeMap::new();
    let (env_files, _, _) = resolved_layers(&instruction, &empty, None);
    assert_eq!(
        env_files.len(),
        2,
        "the walk went on — both entries collected: {env_files:?}"
    );
    assert_eq!(
        env_files[0].0,
        dir.join("ghosts.env"),
        "the missing optional's path is still the path: {env_files:?}"
    );
    assert!(env_files[0].1, "the optional posture rides the pair");
    assert_eq!(
        env_files[1].0,
        dir.join("real.env"),
        "the real entry landed"
    );
    assert!(!env_files[1].1, "the required entry is required");
}

/// THE WALK OPENS WITH THE CWD (120): ONE resolution law, two
/// consumers — the watcher's env-file paths, its `watches` anchor, and
/// its `declared` cwd equal the spawn plan's for BOTH shapes: the
/// shorthand (Law 1: the `cwd` first, against the daemon env alone,
/// then the layers) and the preset (Law 3: the process map first,
/// then the `cwd`, then the preset's layers).
#[test]
fn the_watchers_walk_opens_with_the_cwd() {
    // THE SHORTHAND: the cwd names a DAEMON-env var; the relative
    // env file anchors under it; the watches anchor there too.
    let dir = temp_tree("law-shorthand");
    let work = dir.join("work");
    std::fs::create_dir_all(work.join("logs")).expect("the tree under the cwd");
    std::fs::write(work.join("app.env"), "FROM_FILE=loaded\n").expect("the env file");
    let mut shorthand = instruction(
        &dir,
        Some(PathBuf::from("$ROOT/work")),
        &["./logs"],
        &[],
        &[],
        true,
    );
    shorthand.env.process_env_files =
        vec![crate::config::EnvFile::Path(PathBuf::from("./app.env"))];
    let daemon = BTreeMap::from([(String::from("ROOT"), dir.to_string_lossy().into_owned())]);
    let (env_files, watches, declared) = resolved_layers(&shorthand, &daemon, None);
    let plan = crate::supervisor::spawn::spawn_plan_with(&shorthand, daemon, None)
        .expect("the plan builds");
    assert_eq!(
        declared.as_deref(),
        plan.cwd.as_deref(),
        "the same cwd, the same walk"
    );
    assert_eq!(
        env_files,
        vec![(work.join("app.env"), false)],
        "the file anchored under the resolved cwd, as the plan read it"
    );
    assert_eq!(
        plan.process_file.get("FROM_FILE").map(String::as_str),
        Some("loaded"),
        "the plan loaded the very file the watcher collected"
    );
    assert_eq!(watches.len(), 1, "the watches entry resolved: {watches:?}");
    assert!(
        watches[0].tree && watches[0].path == plan.cwd.as_ref().unwrap().join("logs"),
        "the relative watches rooted under the plan's own cwd: {watches:?}"
    );

    let shorthand_dir = dir;
    // THE PRESET SHAPE: the cwd names a var the PROCESS MAP defines —
    // Law 3's order (the map opens the walk); the preset's relative
    // file anchors under the resolved cwd.
    let dir = temp_tree("law-preset");
    let work = dir.join("p");
    std::fs::create_dir_all(work.join("logs")).expect("the tree under the cwd");
    std::fs::write(work.join("own.env"), "OWN=loaded\n").expect("the preset env file");
    std::fs::write(dir.join("shared.env"), "SHARED=loaded\n").unwrap();
    let mut preset = instruction(
        &dir,
        Some(PathBuf::from("$ROOT/p")),
        &[],
        &["./logs"],
        &[],
        false,
    );
    preset
        .env
        .process_env
        .set("ROOT", dir.to_string_lossy().as_ref());
    preset.env.process_env_files = vec![crate::config::EnvFile::Path(PathBuf::from("shared.env"))];
    preset.env.preset_env_files = vec![crate::config::EnvFile::Path(PathBuf::from("./own.env"))];
    let empty = BTreeMap::new();
    let (env_files, watches, declared) = resolved_layers(&preset, &empty, None);
    let plan =
        crate::supervisor::spawn::spawn_plan_with(&preset, empty, None).expect("the plan builds");
    assert_eq!(
        declared.as_deref(),
        plan.cwd.as_deref(),
        "the preset's cwd read the process map, as the plan's did"
    );
    assert_eq!(
        env_files,
        vec![
            (dir.join("shared.env"), false),
            (work.join("own.env"), false)
        ],
        "the preset's file anchored under the resolved cwd"
    );
    assert_eq!(
        plan.preset_file.get("OWN").map(String::as_str),
        Some("loaded"),
        "the plan loaded the very file the watcher collected"
    );
    assert_eq!(
        watches.len(),
        1,
        "the preset watches entry resolved: {watches:?}"
    );
    assert!(
        watches[0].tree && watches[0].path == plan.cwd.as_ref().unwrap().join("logs"),
        "the preset's relative watches rooted under the plan's cwd: {watches:?}"
    );

    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&shorthand_dir);
}
