use super::*;
use crate::entity::DegradedReason;

const BASE: &str = r#"
processes:
  - name: app
    presets:
      - {name: old, cmd: /bin/sleep, args: ['60']}
      - {name: new, cmd: /bin/sleep, args: ['60'], depends_on: [broken]}
  - {name: broken, cmd: /nonexistent/necroproc-dep}
"#;

#[tokio::test]
async fn swap_and_drift_retry_before_refusal_but_a_standing_preset_bounces() {
    let _cell = crate::test_resources::server().await;
    for action in ["swap", "drift", "edit"] {
        // A failing latch counts a real attempt without briefly opening the gate.
        let yaml = BASE.replace(
            "/nonexistent/necroproc-dep",
            "/bin/sleep, args: ['60'], check: {log: {pattern: absent, timeout: 250ms}}",
        );
        let g = Arc::new(grimoire_from_yaml(&yaml));
        let app = ProcessName::new("app");
        let broken = ProcessName::new("broken");
        g.pin(&broken, None, GATE, None).await.unwrap();
        g.pin(&app, None, GATE, None).await.unwrap();
        let dep = g.metadata(&broken).unwrap();
        assert!(matches!(state_of(&g, "broken"), State::Crashed(_)));
        let attempts = || dep.attempts.load(std::sync::atomic::Ordering::Relaxed);
        let before = attempts();
        if action == "swap" {
            g.pin(&app, Some(&PresetName::new("new")), GATE, None)
                .await
                .unwrap();
        } else {
            let next = if action == "drift" {
                yaml.replace("name: old", "name: replacement")
            } else {
                yaml
            }
            .replacen("args: ['60']", "args: ['59'], depends_on: [broken]", 1);
            let diff = g.apply_diff(&resolved_from_yaml(&next), GATE);
            assert_eq!(diff.restarted, std::slice::from_ref(&app));
        }
        let bounce = action == "edit";
        let expected = if bounce {
            State::Degraded(DegradedReason::Dependency)
        } else {
            State::DepsFailed
        };
        wait_for_named(action, || state_of(&g, "app") == expected).await;
        assert_eq!(attempts(), before + u32::from(!bounce), "{action}");
        assert_eq!(g.metadata(&app).unwrap().deps.lock().len(), 1);
        g.unpin(&app).await.unwrap();
        g.unpin(&broken).await.unwrap();
    }
}

#[tokio::test]
async fn an_execution_edit_constructs_a_new_dependency_without_waiting_for_its_probe() {
    let _cell = crate::test_resources::server().await;
    let yaml = BASE.replace(
        "/nonexistent/necroproc-dep",
        "/bin/sleep, args: ['60'], check: {log: {pattern: absent, timeout: 10s}}",
    );
    let g = Arc::new(grimoire_from_yaml(&yaml));
    let app = ProcessName::new("app");
    g.pin(&app, None, GATE, None).await.unwrap();
    let old = pid_of(&g, "app");
    let next = yaml.replacen("args: ['60']", "args: ['59'], depends_on: [broken]", 1);
    g.apply_diff(&resolved_from_yaml(&next), GATE);
    wait_for(|| state_of(&g, "app") == State::Alive && pid_of(&g, "app") != old).await;
    wait_for(|| state_of(&g, "broken") == State::Rising).await;
    assert_eq!(g.metadata(&app).unwrap().deps.lock().len(), 1);
    g.unpin(&app).await.unwrap();
}

#[tokio::test]
async fn acquisition_retries_only_for_a_closure_and_repin_flips_a_failed_root() {
    let _cell = crate::test_resources::server().await;
    let g = Arc::new(grimoire_from_yaml(BASE));
    let app = ProcessName::new("app");
    let broken = ProcessName::new("broken");
    g.pin(&broken, None, GATE, None).await.unwrap();
    g.acquire(&app, &broken, false).await.unwrap();
    assert!(matches!(state_of(&g, "broken"), State::Crashed(_)));
    g.acquire(&app, &broken, true).await.unwrap();
    assert_eq!(state_of(&g, "broken"), State::RetryingDeps);
    wait_for(|| matches!(state_of(&g, "broken"), State::Crashed(_))).await;
    let repin = g.pin(&broken, None, GATE, None);
    tokio::pin!(repin);
    tokio::select! {
        biased;
        _ = &mut repin => panic!("pin returned before the retry landed"),
        _ = std::future::ready(()) => {}
    }
    assert_eq!(state_of(&g, "broken"), State::RetryingDeps);
    repin.await.unwrap();
    g.unpin(&broken).await.unwrap();
}
