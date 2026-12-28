use super::*;

// ---- the ending's walk: the banish-site pins ----
// `post_cleanup` rides EVERY `banish()` — after the postmortem on a
// witnessed kill, ALONE on a quiet corpse-banish — reading the ended
// attempt's selection BEFORE the clear that is banish's own work.

use std::path::Path;

use crate::entity::LifecycleHook;

/// The ended attempt's book-end liturgies, both appending to ONE
/// marker file: the shared file is the ORDER proof (pm's bytes
/// before pc's), and the selection's own env layer riding the
/// cleanup hook is the READ-BEFORE-THE-CLEAR proof.
fn select_bookends(meta: &Arc<ProcessMetadata>, marker: &Path) {
    let mut instruction = instruction("/bin/sleep");
    instruction.args = vec![String::from("30")];
    instruction.env.process_env.set("CLEANUP_LAYER", "yes");
    let path = marker.display().to_string();
    instruction.postmortem = vec![HookScript {
        cmd: "/bin/sh".to_string(),
        args: vec![String::from("-c"), format!("echo pm >> {path}")],
        ..HookScript::default()
    }];
    instruction.post_cleanup = vec![LifecycleHook {
        cmd: "/bin/sh".to_string(),
        args: vec![
            String::from("-c"),
            format!("echo pc-$NECROPROC_ATTEMPT-$CLEANUP_LAYER >> {path}"),
        ],
        ..Default::default()
    }];
    meta.selection.send_replace(Some(instruction));
}

#[tokio::test]
async fn an_unpin_kill_walks_post_cleanup_after_the_postmortem() {
    let _cell = crate::test_resources::server().await;
    let meta = metadata();
    let dir = std::env::temp_dir().join(format!("necro92-unpin-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("the marker dir creates");
    let marker = dir.join("marker");
    select_bookends(&meta, &marker);
    let grimoire = Arc::new(grimoire(Arc::clone(&meta)));
    let (_keep, tx) = watcher(&grimoire, &meta).await;
    let (event, _) = adoptable(&meta, "sleep 30");
    tx.send(event).expect("watchdog alive");
    tokio::time::sleep(Duration::from_millis(200)).await;

    meta.state.send_replace(State::Alive);
    meta.state.send_replace(State::Dying);
    wait_for_async(|| matches!(*meta.state.borrow(), State::Banished)).await;
    wait_for_async(|| marker.exists()).await;

    // THE ORDER, in the shared file: postmortem's bytes, then the
    // cleanup's — and the env pin: the ended attempt's number AND the
    // selection's own layer stand in the cleanup's line, proving the
    // walk read the selection before banish cleared it.
    let ledger = std::fs::read_to_string(&marker).expect("the walked ledger");
    let pm = ledger.find("pm\n").expect("the postmortem row");
    let pc = ledger.find("pc-1-yes").expect("the cleanup row");
    assert!(
        pm < pc,
        "postmortem first, then the cleanup, the selection's layer in its env: {ledger:?}"
    );
    let text = screen_text(&meta);
    let stopped = text.find("stopped #1 (unpin)").expect("the kill banner");
    let postmortem = text.find("postmortem #1:").expect("the walked death");
    let cleanup = text
        .find("post-cleanup #1:")
        .expect("the cleanup separator");
    let ok = text.find("post-cleanup #1 ok").expect("the settle");
    assert!(
        stopped < postmortem && postmortem < cleanup && cleanup < ok,
        "banner, postmortem, cleanup, settle — the banish's order: {text:?}"
    );
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

#[tokio::test]
async fn a_quiet_corpse_banish_walks_post_cleanup_alone() {
    let _cell = crate::test_resources::server().await;
    let meta = metadata();
    let dir = std::env::temp_dir().join(format!("necro92-corpse-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("the marker dir creates");
    let marker = dir.join("marker");
    select_bookends(&meta, &marker);
    let grimoire = Arc::new(grimoire(Arc::clone(&meta)));
    let (_keep, tx) = watcher(&grimoire, &meta).await;
    // The self-exit: the poll speaks the crash and walks the
    // postmortem; the corpse holds — no banish yet.
    let (event, _) = adoptable(&meta, "exit 3");
    tx.send(event).expect("watchdog alive");
    wait_for_async(|| matches!(*meta.state.borrow(), State::Crashed(_))).await;
    wait_for_async(|| screen_text(&meta).contains("postmortem #1 ok")).await;

    // The corpse's banish: the quiet pass — no kill banner, no second
    // postmortem — and the cleanup ALONE.
    meta.state.send_replace(State::Dying);
    wait_for_async(|| matches!(*meta.state.borrow(), State::Banished)).await;
    wait_for_async(|| marker.exists()).await;
    let ledger = std::fs::read_to_string(&marker).expect("the walked ledger");
    assert!(
        ledger.contains("pc-1-yes"),
        "the cleanup ran on the quiet corpse-banish, the selection's layer in its env: {ledger:?}"
    );
    let text = screen_text(&meta);
    assert!(
        !text.contains("stopped #"),
        "the quiet pass adds no banner: {text:?}"
    );
    assert_eq!(
        text.matches("post-cleanup #1:").count(),
        1,
        "exactly one cleanup walk: {text:?}"
    );
    assert_eq!(
        text.matches("postmortem #1:").count(),
        1,
        "the death's own walk, the poll's, undoubled: {text:?}"
    );
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE ENDING ITSELF cannot be blocked by its own cleanup: an aborted
/// `post_cleanup` walk (the hook's `failure_mode: abort`) stops only
/// the HOOK list — the banish's epilogue (the selection clear, the
/// `Banished` write, the deps release) rides after it unconditionally.
#[tokio::test]
async fn an_aborted_cleanup_walk_cannot_block_the_ending() {
    let _cell = crate::test_resources::server().await;
    let meta = metadata();
    let dir = std::env::temp_dir().join(format!("necro93-abort-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("the marker dir creates");
    let marker = dir.join("marker");
    let path = marker.display().to_string();
    let mut instruction = instruction("/bin/sleep");
    instruction.args = vec![String::from("30")];
    instruction.post_cleanup = vec![
        LifecycleHook {
            cmd: "/bin/sh".to_string(),
            args: vec![String::from("-c"), format!("echo doomed >> {path}; exit 7")],
            failure_mode: crate::entity::HookFailureMode::Abort,
            ..Default::default()
        },
        LifecycleHook {
            cmd: "/bin/sh".to_string(),
            args: vec![String::from("-c"), format!("echo second >> {path}")],
            ..Default::default()
        },
    ];
    meta.selection.send_replace(Some(instruction));
    let grimoire = Arc::new(grimoire(Arc::clone(&meta)));
    let (_keep, tx) = watcher(&grimoire, &meta).await;
    let (event, _) = adoptable(&meta, "sleep 30");
    tx.send(event).expect("watchdog alive");
    tokio::time::sleep(Duration::from_millis(200)).await;

    meta.state.send_replace(State::Alive);
    meta.state.send_replace(State::Dying);
    wait_for_async(|| matches!(*meta.state.borrow(), State::Banished)).await;

    // The walk aborted — and the ending completed anyway: the state
    // is `Banished` (asserted above), the selection is cleared, and
    // the keep-alive vec drained (the release).
    let text = screen_text(&meta);
    assert!(
        text.contains("post-cleanup aborted (#1)"),
        "the abort separator spoke on the glass: {text:?}"
    );
    assert!(
        !text.contains("post-cleanup #2:"),
        "the walk's remaining hook never spoke: {text:?}"
    );
    assert!(
        meta.selection.borrow().is_none(),
        "the selection clear rode after the aborted walk"
    );
    assert!(
        meta.deps.lock().is_empty(),
        "the deps release rode after the aborted walk"
    );
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
