use super::*;

/// THE PROBE'S LAW: the first response carrying the expected
/// status IS the transition — the daemon executes the probe (the
/// in-process server is the endpoint), the flip lands within a
/// probe interval of the conforming answer, and the latch rides
/// the same stroke as every other evaluator's.
#[test]
fn the_http_probe_flips_when_the_endpoint_answers_the_status() {
    tcp_test(async {
        let meta = metadata();
        meta.state.send_replace(crate::entity::State::Rising);
        meta.health.send_replace(Health::Pending);
        let port = canned_status_server("HTTP/1.1 200 OK", "OK").await;
        let state = meta.state.subscribe();
        let (kill_tx, mut kill_rx) = kill_channel();
        let check = Check::Http {
            url: format!("http://127.0.0.1:{port}/healthz"),
            status: None,
            timeout: None,
            frequency: None,
        };
        let task = tokio::spawn(super::probe_http(
            state,
            meta.clone(),
            None,
            kill_tx,
            check,
            |_| {},
        ));

        wait_for(|| *meta.state.borrow() == crate::entity::State::Alive).await;
        assert_eq!(
            *meta.health.borrow(),
            Health::Healthy,
            "the transition and the latch are one stroke"
        );
        wait_for(|| task.is_finished()).await;
        assert!(
            {
                tokio::time::sleep(Duration::from_millis(100)).await;
                kill_rx.try_recv().is_err()
            },
            "a passing probe names no verdict"
        );
    });
}

/// A never-conforming endpoint burns the window: every probe
/// answers the WRONG status, the check stays pending, and the
/// verdict window names the daemon's verdict through the kill
/// channel — the same ending the log watch draws for a mute
/// child, pointed at an endpoint instead of a feed.
#[test]
fn the_http_probe_names_the_verdict_when_the_status_never_matches() {
    tcp_test(async {
        let meta = metadata();
        meta.state.send_replace(crate::entity::State::Rising);
        meta.health.send_replace(Health::Pending);
        let port = canned_status_server("HTTP/1.1 500 Internal Server Error", "nope").await;
        let state = meta.state.subscribe();
        let (kill_tx, mut kill_rx) = kill_channel();
        let check = Check::Http {
            url: format!("http://127.0.0.1:{port}/healthz"),
            status: None,
            timeout: Some(Duration::from_secs(1)),
            frequency: None,
        };
        let task = tokio::spawn(super::probe_http(
            state,
            meta.clone(),
            None,
            kill_tx,
            check,
            |_| {},
        ));

        wait_for(|| task.is_finished()).await;
        assert_eq!(
            *meta.state.borrow(),
            crate::entity::State::Rising,
            "the task names the verdict; the WATCHER ends the attempt"
        );
        assert_eq!(
            *meta.health.borrow(),
            Health::Pending,
            "the task does not touch the fact"
        );
        assert!(
            matches!(
                kill_rx.try_recv(),
                Ok(crate::entity::WatchEvent::Healthcheck)
            ),
            "the burned window names the verdict"
        );
    });
}

/// THE CONNECT PROBE'S LAW: the first TCP connect that lands IS
/// the transition — a bare connect proves someone is listening,
/// the flip is the same guarded stroke as every other
/// evaluator's, and a passing probe names no verdict.
#[test]
fn the_port_probe_flips_when_someone_is_listening() {
    tcp_test(async {
        let meta = metadata();
        meta.state.send_replace(crate::entity::State::Rising);
        meta.health.send_replace(Health::Pending);
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .expect("the test listener binds");
        let port = listener.local_addr().expect("the bound address").port();
        let state = meta.state.subscribe();
        let (kill_tx, mut kill_rx) = kill_channel();
        let check = Check::Port {
            host: String::from("127.0.0.1"),
            port,
            timeout: None,
            frequency: None,
        };
        let task = tokio::spawn(super::probe_port(
            state,
            meta.clone(),
            None,
            kill_tx,
            check,
            |_| {},
        ));

        wait_for(|| *meta.state.borrow() == crate::entity::State::Alive).await;
        assert_eq!(
            *meta.health.borrow(),
            Health::Healthy,
            "the transition and the latch are one stroke"
        );
        wait_for(|| task.is_finished()).await;
        assert!(
            {
                tokio::time::sleep(Duration::from_millis(100)).await;
                kill_rx.try_recv().is_err()
            },
            "a passing probe names no verdict"
        );
        drop(listener);
    });
}

/// A never-listening address burns the window: every connect is
/// refused (the listener is gone before the probe arms), the
/// check stays pending, and the verdict window names the daemon's
/// verdict through the kill channel.
#[test]
fn the_port_probe_names_the_verdict_when_nobody_ever_listens() {
    tcp_test(async {
        let meta = metadata();
        meta.state.send_replace(crate::entity::State::Rising);
        meta.health.send_replace(Health::Pending);
        // Reserve an ephemeral port, then drop the listener: the
        // address refuses connects (nobody bound). The reclaim race
        // (the kernel handing the port to another process within the
        // second the probe runs) is the test's only exposure.
        let port = {
            let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
                .await
                .expect("the reservation binds");
            listener.local_addr().expect("the bound address").port()
        };
        let state = meta.state.subscribe();
        let (kill_tx, mut kill_rx) = kill_channel();
        let check = Check::Port {
            host: String::from("127.0.0.1"),
            port,
            timeout: Some(Duration::from_secs(1)),
            frequency: None,
        };
        let task = tokio::spawn(super::probe_port(
            state,
            meta.clone(),
            None,
            kill_tx,
            check,
            |_| {},
        ));

        wait_for(|| task.is_finished()).await;
        assert_eq!(
            *meta.state.borrow(),
            crate::entity::State::Rising,
            "the task names the verdict; the WATCHER ends the attempt"
        );
        assert_eq!(
            *meta.health.borrow(),
            Health::Pending,
            "the task does not touch the fact"
        );
        assert!(
            matches!(
                kill_rx.try_recv(),
                Ok(crate::entity::WatchEvent::Healthcheck)
            ),
            "the burned window names the verdict"
        );
    });
}

/// THE UDS PROBE'S LAW: the first Unix-stream connect that lands
/// IS the transition — a bare connect proves the path is served,
/// the flip is the same guarded stroke as every other
/// evaluator's, and a passing probe names no verdict.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_uds_probe_flips_when_the_path_accepts_the_connect() {
    let meta = metadata();
    meta.state.send_replace(crate::entity::State::Rising);
    meta.health.send_replace(Health::Pending);
    let path = std::env::temp_dir().join(format!("necroproc-uds-flip-{}.sock", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let listener = tokio::net::UnixListener::bind(&path).expect("the test listener binds");
    let path_string = path.display().to_string();
    let state = meta.state.subscribe();
    let (kill_tx, mut kill_rx) = kill_channel();
    let check = Check::Uds {
        path: path_string.clone(),
        timeout: None,
        frequency: None,
    };
    let task = tokio::spawn(super::probe_uds(
        state,
        meta.clone(),
        None,
        kill_tx,
        check,
        |_| {},
    ));

    wait_for(|| *meta.state.borrow() == crate::entity::State::Alive).await;
    assert_eq!(
        *meta.health.borrow(),
        Health::Healthy,
        "the transition and the latch are one stroke"
    );
    wait_for(|| task.is_finished()).await;
    assert!(
        {
            tokio::time::sleep(Duration::from_millis(100)).await;
            kill_rx.try_recv().is_err()
        },
        "a passing probe names no verdict"
    );
    drop(listener);
    let _ = std::fs::remove_file(&path);
}

/// THE EXISTS-BUT-DEAF TRAP: the path EXISTING proves nothing —
/// a plain file wearing the socket's name refuses every connect,
/// the check stays pending, and the verdict window names the
/// daemon's verdict. Existence alone never opens a gate; the
/// connect is the evidence.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_uds_probe_names_the_verdict_when_the_path_is_deaf() {
    let meta = metadata();
    meta.state.send_replace(crate::entity::State::Rising);
    meta.health.send_replace(Health::Pending);
    // A PLAIN FILE at the path: it exists (a stat would pass),
    // but nothing is listening — every connect fails (ENOTSOCK).
    let path = std::env::temp_dir().join(format!("necroproc-uds-deaf-{}.sock", std::process::id()));
    std::fs::write(&path, b"not a socket").expect("the plain file");
    let state = meta.state.subscribe();
    let (kill_tx, mut kill_rx) = kill_channel();
    let check = Check::Uds {
        path: path.display().to_string(),
        timeout: Some(Duration::from_secs(1)),
        frequency: None,
    };
    let task = tokio::spawn(super::probe_uds(
        state,
        meta.clone(),
        None,
        kill_tx,
        check,
        |_| {},
    ));

    wait_for(|| task.is_finished()).await;
    assert_eq!(
        *meta.state.borrow(),
        crate::entity::State::Rising,
        "the task names the verdict; the WATCHER ends the attempt"
    );
    assert_eq!(
        *meta.health.borrow(),
        Health::Pending,
        "the task does not touch the fact"
    );
    assert!(
        matches!(
            kill_rx.try_recv(),
            Ok(crate::entity::WatchEvent::Healthcheck)
        ),
        "the burned window names the verdict"
    );
    let _ = std::fs::remove_file(&path);
}
