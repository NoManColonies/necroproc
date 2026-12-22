use super::super::death::detect_death;
use super::super::retry::drive_retry;
use super::*;

fn refused_retry() -> (Arc<ProcessMetadata>, ProcessName, Arc<Grimoire>) {
    let meta = metadata();
    let name = ProcessName::new(NAME);
    let registry = Arc::new(grimoire(meta.clone()));
    let mut body = meta.default_pin();
    body.depends_on.push(ProcessName::new("unconfigured"));
    meta.config_view
        .write()
        .presets
        .insert(body.preset.clone(), body.clone());
    meta.announce_selection(&body);
    meta.attempts.store(1, std::sync::atomic::Ordering::Relaxed);
    let prior = State::Degraded(crate::entity::DegradedReason::Dependency);
    meta.state.send_replace(prior.clone());
    assert!(registry.claim_retry(&name, &meta, &prior, None));
    (meta, name, registry)
}

#[tokio::test]
async fn refused_retry_restores_dependency_degradation_only_for_a_live_child() {
    let (meta, name, registry) = refused_retry();
    let (WatchEvent::Adopt { child, pump }, pid) = adoptable(&meta, "exec sleep 60") else {
        unreachable!()
    };
    let mut child = ChildGuard::new(child);
    let mut pump = Some(pump);
    drive_retry(
        &name, &meta, &registry, &mut None, &mut None, &mut child, &mut pump,
    )
    .await;
    assert_eq!(
        *meta.state.borrow(),
        State::Degraded(crate::entity::DegradedReason::Dependency)
    );
    assert_eq!(child.as_mut().unwrap().process_id(), Some(pid));
    assert!(child.as_mut().unwrap().try_wait().unwrap().is_none());
    assert!(pump.is_some());
    assert_eq!(*meta.last_death.lock(), None);
}

#[tokio::test]
async fn retry_owns_the_pump_left_by_a_poll_under_its_mark() {
    let (meta, name, registry) = refused_retry();
    let (WatchEvent::Adopt { child, pump }, _) = adoptable(&meta, "echo last-byte; exit 3") else {
        unreachable!()
    };
    let mut child = ChildGuard::new(child);
    let mut pump = Some(pump);
    wait_for_async(|| {
        detect_death(&name, &meta, &mut child, &mut pump);
        !child.is_some()
    })
    .await;
    assert!(pump.is_some());
    assert_eq!(*meta.last_death.lock(), None);
    drive_retry(
        &name, &meta, &registry, &mut None, &mut None, &mut child, &mut pump,
    )
    .await;
    assert_eq!(*meta.state.borrow(), State::DepsFailed);
    assert!(pump.is_none());
    let text = screen_text(&meta);
    assert!(text.find("last-byte").unwrap() < text.find("stopped #1 (deps-failed)").unwrap());
    assert!(!text.contains("refused (") && !text.contains("crashed #"));
    assert_eq!(
        meta.last_death.lock().unwrap().reason,
        crate::entity::DeathReason::DepsFailed
    );
}
