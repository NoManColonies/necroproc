use super::*;

#[test]
fn workspace_env_reconciliation_tracks_only_the_effective_base() {
    let _cell = crate::test_resources::server_sync();
    let (ledger, path) = ledger_with(GOOD);
    let dir = path.parent().unwrap();
    let env = dir.join("paths.env");
    let edit = |text: &str| std::fs::write(&env, text).unwrap();
    edit("BASE=one\n");
    std::fs::create_dir_all(dir.join("sub")).unwrap();
    std::fs::write(
        dir.join("sub/task.yaml"),
        "tasks: [{name: job, cmd: run}]\n",
    )
    .unwrap();
    std::fs::write(&path, "server: {env_files: [paths.env]}\nworkspace: {name: ops, cwd: '$BASE'}\nincludes: [sub/task.yaml]\n").unwrap();
    ledger.observe().unwrap();
    let apply = || {
        let candidate = ledger.take_appliable().unwrap();
        ledger.store_applied(
            candidate.server,
            candidate.digest,
            candidate.files,
            candidate.resolved,
            Default::default(),
        );
        crate::config::install_server_layer(None);
    };
    apply();
    edit("BASE=./one\nOTHER=changed\n");
    assert!(ledger.reconcile().is_none());
    edit("BASE=two\n");
    let two = ledger.reconcile().unwrap();
    let approval = ledger.pending_config().unwrap();
    assert!(ledger.reconcile().is_none());
    edit("BASE=three\n");
    let three = ledger.reconcile().unwrap();
    assert_ne!(two.digest, three.digest);
    assert!(ledger.take_matching(Some(&approval)).is_none());
    ledger.take_any().unwrap();
    edit("BASE=three\nUNRELATED=yes\n");
    assert!(ledger.reconcile().is_none());
    assert_eq!(ledger.observe().unwrap(), three);
    edit("BASE=one\n");
    assert!(ledger.reconcile().is_none());
    assert_eq!(ledger.state(), PendingState::None);
    edit("OTHER=bad\n");
    assert!(matches!(
        ledger.reconcile().unwrap().kind,
        AnnouncementKind::Error { .. }
    ));
    assert!(ledger.take_appliable().is_none());
    assert!(ledger.reconcile().is_none());
    edit("BASE=three\n");
    assert_eq!(ledger.reconcile().unwrap(), three);
    apply();
    assert!(ledger.observe().is_none());
    let current = ledger.current();
    assert_eq!(current.workspaces.len(), 1);
    assert_eq!(
        current.tasks[&crate::entity::ProcessName::new("ops/job")].config_dir,
        dir.canonicalize().unwrap().join("sub/three")
    );
}

#[test]
fn workspace_digest_covers_inherited_files_and_preserves_static_bytes() {
    let (_, path, _) = ledger_with_include();
    let mut loaded = crate::config::load(&path).unwrap();
    for (file, bytes) in loaded.composition.composed_bytes() {
        assert_eq!(bytes, std::fs::read(file).unwrap());
    }
    std::fs::write(
        &path,
        "workspace: {name: ops, cwd: '$PWD'}\nincludes: [extra.yaml]\n",
    )
    .unwrap();
    loaded = crate::config::load(&path).unwrap();
    let (before, files) = ConfigLedger::snapshot(&loaded);
    assert_eq!(loaded.composition.directories.len(), 1);
    loaded
        .composition
        .anchors
        .get_mut(&files[1])
        .unwrap()
        .push("changed");
    assert_ne!(before, ConfigLedger::snapshot(&loaded).0);
}
