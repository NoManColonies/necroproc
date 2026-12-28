use super::*;

#[tokio::test]
async fn restart_gate_refuses_spawn_failure_nonzero_and_timeout() {
    let _cell = crate::test_resources::server().await;
    for (command, args, timeout, verdict) in [
        ("/no/such/restart-hook", vec![], None, "exit 127"),
        ("/bin/sh", vec!["-c", "exit 3"], None, "exit 3"),
        (
            "/bin/sh",
            vec!["-c", "sleep 30 & exit 0"],
            Some(Duration::from_millis(100)),
            "timeout",
        ),
    ] {
        let meta = bare_meta();
        meta.state.send_replace(State::Restarting);
        let mut body = instruction();
        body.on_restart = vec![
            LifecycleHook {
                cmd: command.to_owned(),
                args: args.into_iter().map(str::to_owned).collect(),
                timeout,
                failure_mode: HookFailureMode::Ignored,
                ..Default::default()
            },
            LifecycleHook {
                cmd: "/bin/true".to_owned(),
                ..Default::default()
            },
        ];
        let error = run_on_restart(&meta, &body, Watch::Restart)
            .await
            .expect_err("any gate failure refuses the restart");
        assert!(error.contains(verdict), "{error}");
        let screen = meta.screen_text();
        assert!(screen.contains("on-restart #1 failed"), "{screen}");
        assert!(!screen.contains("on-restart #2"), "{screen}");
    }
}
