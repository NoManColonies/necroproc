//! The hooks' own secrets (132): the read at the hook's own spawn,
//! the isolation (the process's list never reaches a hook), and the
//! read failure's 127-shaped ending. THE MOCK STORE serves —
//! platform-independent, in-memory: the injection MECHANICS are the
//! subject here, never the store (131's guard is the real keychain's,
//! in the E2E suite).

use super::*;

use crate::entity::SecretRef;

/// The mock store under the default seat: `set_default_store`
/// overwrites freely, so every test re-seeds its own.
fn seed_mock_store() {
    keyring_core::set_default_store(
        keyring_core::mock::Store::new().expect("the mock store builds"),
    );
}

fn seed(name: &str, value: &str) {
    keyring_core::Entry::new(crate::secret::SERVICE, name)
        .expect("the entry builds")
        .set_password(value)
        .expect("the seed lands");
}

fn hook_secret(name: &str, env: &str) -> SecretRef {
    SecretRef {
        namespace: "default".into(),
        name: name.to_string(),
        env: env.to_string(),
    }
}

/// THE INJECTION, WHOLE: a process declaring its own secret and a
/// pre-spawn hook declaring ITS own — the hook reads the hook's
/// alone (the value arrives in its env), the process's never reaches
/// it, and the stroke bequeaths nothing.
#[test]
fn the_hook_reads_its_own_secret_and_never_the_processs() {
    seed_mock_store();
    seed("hook-pass", "hush");
    seed("process-pass", "loud");

    let mut body = instruction();
    body.secrets = vec![hook_secret("process-pass", "PROCESS_SECRET")];
    body.pre_spawn = vec![crate::entity::HookScript {
        cmd: String::from("/bin/sh"),
        args: vec![
            String::from("-c"),
            String::from("echo own=${HOOK_SECRET:-none}; echo proc=${PROCESS_SECRET:-none}"),
        ],
        secrets: vec![hook_secret("hook-pass", "HOOK_SECRET")],
        ..crate::entity::HookScript::default()
    }];

    let meta = bare_meta();
    meta.state.send_replace(State::Rising);
    let (deltas, stdin) = run_pre_spawn(
        &ProcessName::new("hooked"),
        &meta,
        &body,
        &plan_with(&[], None),
        1,
        &daemon(&[]),
    )
    .expect("the walk succeeds");
    let screen = meta.screen_text();
    assert!(
        screen.contains("own=hush"),
        "the hook's own value arrived: {screen}"
    );
    assert!(
        screen.contains("proc=none"),
        "the process's secret never reaches the hook: {screen}"
    );
    assert!(
        deltas.is_empty() && stdin.is_none(),
        "the secrets' stroke is not a bequest: {deltas:?} {stdin:?}"
    );
}

/// THE READ FAILURE'S SHAPE: a hook naming a secret the store does
/// not hold fails like a script that could not start — the
/// 127-shaped ending, the walk's own `PreSpawn` refusal, the secret
/// NAMED on the stderr channel and never a value.
#[test]
fn a_missing_secret_is_the_hook_spawn_failure_shape() {
    seed_mock_store();

    let mut body = instruction();
    body.pre_spawn = vec![crate::entity::HookScript {
        cmd: String::from("/bin/sh"),
        args: vec![String::from("-c"), String::from("echo never")],
        secrets: vec![hook_secret("no-such-hook-pass", "HOOK_SECRET")],
        ..crate::entity::HookScript::default()
    }];

    let meta = bare_meta();
    meta.state.send_replace(State::Rising);
    let err = run_pre_spawn(
        &ProcessName::new("hooked"),
        &meta,
        &body,
        &plan_with(&[], None),
        1,
        &daemon(&[]),
    )
    .expect_err("the missing secret fails the walk");
    assert!(
        matches!(err, SpawnError::PreSpawn { index: 1, .. }),
        "the walk's own refusal family: {err:?}"
    );
    let screen = meta.screen_text();
    assert!(
        screen.contains("no secret named no-such-hook-pass"),
        "the secret is named, never a value: {screen}"
    );
    assert!(
        screen.contains("exit 127"),
        "the 127-shaped ending: {screen}"
    );
}
