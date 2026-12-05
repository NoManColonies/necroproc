use super::*;

mod check;

#[test]
fn newtypes_display_and_compare_by_their_inner_string() {
    let name = ProcessName::new("api");
    assert_eq!(name.as_str(), "api");
    assert_eq!(name.to_string(), "api");
    assert_eq!(name, ProcessName::new("api"));
    assert!(PresetName::new("production").as_str().starts_with("prod"));
}

#[test]
fn states_carry_their_reason_and_compare_structurally() {
    assert_eq!(State::Alive, State::Alive);
    assert_eq!(
        State::Crashed(CrashReason::Exited(Some(3))),
        State::Crashed(CrashReason::Exited(Some(3)))
    );
    // THE NEW WORD: degraded rides the wire as the bare snake_case
    // string beside `alive` — zero protocol shape change, the
    // state watch → SSE → surfaces fan-out carries it untouched.
    assert_eq!(
        serde_json::to_value(State::Degraded).expect("serializes"),
        serde_json::json!("degraded"),
        "the wire word is the state's word"
    );
    // THE HOLD WORDS: the holds and the retry command
    // ride the wire as the hyphenated strings beside `alive` —
    // zero protocol shape change, the state watch → SSE →
    // surfaces fan-out carries them untouched.
    assert_eq!(
        serde_json::to_value(State::DepsFailed).expect("serializes"),
        serde_json::json!("deps-failed"),
        "the hold's wire word is hyphenated"
    );
    assert_eq!(
        serde_json::to_value(State::RetryingDeps).expect("serializes"),
        serde_json::json!("retrying-deps"),
        "the retry command's wire word is hyphenated"
    );
    let back: State =
        serde_json::from_value(serde_json::json!("deps-failed")).expect("round-trips");
    assert_eq!(back, State::DepsFailed);
    let back: State =
        serde_json::from_value(serde_json::json!("retrying-deps")).expect("round-trips");
    assert_eq!(back, State::RetryingDeps);
    let back: State = serde_json::from_value(serde_json::json!("degraded")).expect("round-trips");
    assert_eq!(back, State::Degraded);
    assert_ne!(
        State::Crashed(CrashReason::Exited(Some(3))),
        State::Crashed(CrashReason::Exited(None))
    );
    assert_ne!(
        State::Crashed(CrashReason::SpawnFailed),
        State::Crashed(CrashReason::LostDependency)
    );
}

#[test]
fn the_default_stop_timeout_is_five_seconds() {
    assert_eq!(DEFAULT_STOP_TIMEOUT, Duration::from_secs(5));
}

#[test]
fn the_health_fact_suffixes_only_pending_and_failed() {
    // The one vocabulary: pending and failed are news; none and
    // healthy are the quiet defaults every surface stays silent on.
    assert_eq!(Health::None.as_fact(), None);
    assert_eq!(Health::Healthy.as_fact(), None);
    assert_eq!(Health::Pending.as_fact(), Some("pending"));
    assert_eq!(Health::Failed.as_fact(), Some("failed"));
    // The wire words are the enum's snake_case names.
    assert_eq!(
        serde_json::to_value(Health::Pending).expect("serializes"),
        serde_json::json!("pending")
    );
}
