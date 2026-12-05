use super::*;

#[test]
fn the_check_union_speaks_the_log_watch_and_names_its_waiting() {
    let check = Check::Log {
        pattern: "database system is ready".to_string(),
        timeout: None,
    };
    // The externally-tagged shape the YAML schema renders as a
    // union: one method key per variant; the unset timeout is
    // the default's business, not the wire's (skipped at rest).
    let json = serde_json::to_value(&check).expect("the check serializes");
    assert_eq!(
        json,
        serde_json::json!({"log": {"pattern": "database system is ready"}}),
        "{json}"
    );
    let back: Check = serde_json::from_value(json).expect("the check parses");
    assert_eq!(back, check);
    // The refusal's phrase: the pending check named with the
    // method's own words.
    assert_eq!(
        check.describe(),
        "waiting for log line 'database system is ready'"
    );
    // The verdict window: unset takes the default; explicit wins.
    assert_eq!(check.timeout(), DEFAULT_CHECK_TIMEOUT);
    assert_eq!(
        Check::Log {
            pattern: "x".to_string(),
            timeout: Some(Duration::from_secs(2)),
        }
        .timeout(),
        Duration::from_secs(2)
    );
}

#[test]
fn the_check_timeout_parses_and_refuses_junk() {
    // Both input forms parse — the bare number is SECONDS, the
    // humanized string the same vocabulary; a typo'd or
    // unit-less spelling refuses.
    let explicit: Check = serde_json::from_str(r#"{"log": {"pattern": "ready", "timeout": 2}}"#)
        .expect("the bare form parses");
    assert_eq!(explicit.timeout(), Duration::from_secs(2));
    let humanized: Check =
        serde_json::from_str(r#"{"log": {"pattern": "ready", "timeout": "2s"}}"#)
            .expect("the humanized form parses");
    assert_eq!(humanized.timeout(), Duration::from_secs(2));
    assert!(
        serde_json::from_str::<Check>(r#"{"log": {"pattern": "r", "timeout": "soon"}}"#).is_err(),
        "the timeout is a duration, not prose"
    );
    assert!(
        serde_json::from_str::<Check>(r#"{"log": {"pattern": "r", "timeout": "2x"}}"#).is_err(),
        "unknown unit units refuse"
    );
}

#[test]
fn the_survival_proxy_parses_the_bare_seconds_and_names_its_window() {
    // The survival proxy's shape: the method key carries the
    // window itself — `timeout: 3` (bare = seconds) — no nested
    // map to spell. The newtype keeps the derive's wire rendering
    // collapsed to the same shape, the EMISSION humanized
    // (`"3s"`): YAML, wire, and schema all speak one vocabulary.
    let check: Check = serde_json::from_str(r#"{"timeout": 3}"#).expect("the proxy parses");
    assert_eq!(check, Check::Timeout(Duration::from_secs(3)));
    let json = serde_json::to_value(&check).expect("the check serializes");
    assert_eq!(json, serde_json::json!({"timeout": "3s"}), "{json}");
    // The humanized input form — same variant, sub-second able:
    let human: Check =
        serde_json::from_str(r#"{"timeout": "500ms"}"#).expect("the humanized form parses");
    assert_eq!(human, Check::Timeout(Duration::from_millis(500)));
    assert_eq!(
        serde_json::to_value(&human).expect("the check serializes"),
        serde_json::json!({"timeout": "500ms"}),
        "the emission round-trips"
    );
    // The refusal's phrase and the window: the survival window
    // IS the verdict window (the pass fires at the deadline; the
    // healthcheck-failed verdict can never draw first) — spoken
    // by the shared humanizer ("surviving 3s", "surviving
    // 500ms").
    assert_eq!(check.describe(), "surviving 3s");
    assert_eq!(check.timeout(), Duration::from_secs(3));
    assert_eq!(human.describe(), "surviving 500ms");
    assert_eq!(human.timeout(), Duration::from_millis(500));
    assert!(
        serde_json::from_str::<Check>(r#"{"timeout": -1}"#).is_err(),
        "durations are unsigned"
    );
    assert!(
        serde_json::from_str::<Check>(r#"{"timeout": {"seconds": 3}}"#).is_err(),
        "the payload is the bare count, not a map"
    );
    assert!(
        serde_json::from_str::<Check>(r#"{"timeout": "3x"}"#).is_err(),
        "the string form obeys the grammar"
    );
}

#[test]
fn the_http_probe_parses_the_url_and_defaults_the_status() {
    // The http probe's shape: the method key carries the probe's
    // own struct — the URL required, the expected status and the
    // verdict window optional. Unset fields are SKIPPED on the
    // wire: the round-trip carries only what the author spelled.
    let check: Check =
        serde_json::from_str(r#"{"http": {"url": "http://127.0.0.1:8080/healthz"}}"#)
            .expect("the probe parses");
    assert_eq!(
        check,
        Check::Http {
            url: "http://127.0.0.1:8080/healthz".to_string(),
            status: None,
            timeout: None,
            frequency: None,
        }
    );
    let json = serde_json::to_value(&check).expect("the check serializes");
    assert_eq!(
        json,
        serde_json::json!({"http": {"url": "http://127.0.0.1:8080/healthz"}}),
        "{json}"
    );
    // The refusal's phrase names the URL and the EXPECTED status
    // (the default 200 spelled out — the phrase is what a gate
    // refusal renders, and "answer 200" beats "answer None").
    assert_eq!(
        check.describe(),
        "waiting for http://127.0.0.1:8080/healthz to answer 200"
    );
    assert_eq!(
        check.timeout(),
        DEFAULT_CHECK_TIMEOUT,
        "the window falls to the shared default"
    );
    // Explicit spellings parse and render.
    let explicit: Check = serde_json::from_str(
        r#"{"http": {"url": "http://127.0.0.1:8080/healthz", "status": 204, "timeout": 5}}"#,
    )
    .expect("the explicit probe parses");
    assert_eq!(explicit.timeout(), Duration::from_secs(5));
    assert_eq!(
        serde_json::to_value(&explicit).expect("serializes"),
        serde_json::json!({
            "http": {
                "url": "http://127.0.0.1:8080/healthz",
                "status": 204,
                "timeout": "5s",
            }
        }),
        "the emission is the humanized form"
    );
    assert_eq!(
        explicit.describe(),
        "waiting for http://127.0.0.1:8080/healthz to answer 204"
    );
    // Junk refuses: a negative status is not a status, an
    // unknown field inside the probe is a typo, and a bare URL
    // payload is not the method's shape.
    assert!(
        serde_json::from_str::<Check>(r#"{"http": {"url": "http://127.0.0.1:1/x", "status": -1}}"#)
            .is_err(),
        "statuses are unsigned"
    );
    assert!(
        serde_json::from_str::<Check>(
            r#"{"http": {"url": "http://127.0.0.1:1/x", "verb": "HEAD"}}"#
        )
        .is_err(),
        "the probe takes url/status/timeout, not a verb"
    );
    assert!(
        serde_json::from_str::<Check>(r#"{"http": "http://127.0.0.1:1/x"}"#).is_err(),
        "the payload is the probe's struct, not a bare string"
    );
}

#[test]
fn the_frequency_speaks_both_duration_forms_and_refuses_zero() {
    // THE CONTINUOUS SWITCH: presence is the law — a frequency
    // means the probe never stops asking. Both duration forms
    // parse to the same value (bare 1 = seconds = "1s").
    let bare: Check = serde_json::from_str(
        r#"{"http": {"url": "http://127.0.0.1:8080/healthz", "frequency": 1}}"#,
    )
    .expect("the bare form parses");
    let humanized: Check = serde_json::from_str(
        r#"{"http": {"url": "http://127.0.0.1:8080/healthz", "frequency": "1s"}}"#,
    )
    .expect("the humanized form parses");
    assert_eq!(bare, humanized, "bare 1 and \"1s\" are one value");
    assert_eq!(
        bare,
        Check::Http {
            url: "http://127.0.0.1:8080/healthz".to_string(),
            status: None,
            timeout: None,
            frequency: Some(Duration::from_secs(1)),
        }
    );
    // The sub-second cadence — the flap-sampler's shape — and
    // the humanized emission (skipped when absent, spelled when
    // present).
    let subsecond: Check =
        serde_json::from_str(r#"{"http": {"url": "http://127.0.0.1:1/x", "frequency": "250ms"}}"#)
            .expect("the sub-second cadence parses");
    assert_eq!(
        serde_json::to_value(&subsecond).expect("serializes"),
        serde_json::json!({
            "http": {
                "url": "http://127.0.0.1:1/x",
                "frequency": "250ms",
            }
        }),
        "the emission is the humanized form"
    );
    // ZERO REFUSES — the ruling: a zero cadence is a hot loop
    // hammering the endpoint, not a schedule; config that means
    // nothing fails fast at load. Both forms refuse.
    let zero_bare = serde_json::from_str::<Check>(
        r#"{"http": {"url": "http://127.0.0.1:1/x", "frequency": 0}}"#,
    )
    .expect_err("bare zero refuses")
    .to_string();
    assert!(
        zero_bare.contains("greater than zero"),
        "the refusal names the law: {zero_bare}"
    );
    assert!(
        serde_json::from_str::<Check>(
            r#"{"http": {"url": "http://127.0.0.1:1/x", "frequency": "0ms"}}"#
        )
        .is_err(),
        "humanized zero refuses too"
    );
    // THE PORT JOINS THE CLUB: the same vocabulary, the same
    // zero refusal — the port variant's cadence parses both
    // forms and refuses zero at load, byte-for-byte the http
    // law.
    let port_bare: Check =
        serde_json::from_str(r#"{"port": {"host": "127.0.0.1", "port": 5432, "frequency": 1}}"#)
            .expect("the port cadence parses");
    assert_eq!(
        port_bare,
        Check::Port {
            host: "127.0.0.1".to_string(),
            port: 5432,
            timeout: None,
            frequency: Some(Duration::from_secs(1)),
        }
    );
    let port_zero = serde_json::from_str::<Check>(
        r#"{"port": {"host": "127.0.0.1", "port": 5432, "frequency": 0}}"#,
    )
    .expect_err("port zero refuses")
    .to_string();
    assert!(
        port_zero.contains("greater than zero"),
        "the refusal names the law: {port_zero}"
    );
    // AND THE UDS COMPLETES THE MENU: the same vocabulary, the
    // same zero refusal — all three probe methods speak the
    // continuous law identically.
    let uds_bare: Check =
        serde_json::from_str(r#"{"uds": {"path": "/tmp/pg.sock", "frequency": 1}}"#)
            .expect("the uds cadence parses");
    assert_eq!(
        uds_bare,
        Check::Uds {
            path: "/tmp/pg.sock".to_string(),
            timeout: None,
            frequency: Some(Duration::from_secs(1)),
        }
    );
    let uds_zero =
        serde_json::from_str::<Check>(r#"{"uds": {"path": "/tmp/pg.sock", "frequency": 0}}"#)
            .expect_err("uds zero refuses")
            .to_string();
    assert!(
        uds_zero.contains("greater than zero"),
        "the refusal names the law: {uds_zero}"
    );
    // THE EDGE-TRIGGERED REFUSAL: `log` is a line said once — a
    // frequency on it means nothing, and the payload struct's
    // deny_unknown_fields refuses structurally (no validation
    // machinery to maintain).
    let log_refusal =
        serde_json::from_str::<Check>(r#"{"log": {"pattern": "ready", "frequency": "1s"}}"#)
            .expect_err("a frequency on log refuses");
    assert!(
        log_refusal.to_string().contains("frequency"),
        "the refusal names the unknown field: {log_refusal}"
    );
}

#[test]
fn the_port_probe_parses_the_address_and_defaults_the_window() {
    // The port probe's shape: the method key carries the probe's
    // own struct — host + port required, the verdict window
    // optional. Unset fields are SKIPPED on the wire: the
    // round-trip carries only what the author spelled.
    let check: Check = serde_json::from_str(r#"{"port": {"host": "127.0.0.1", "port": 5432}}"#)
        .expect("the probe parses");
    assert_eq!(
        check,
        Check::Port {
            host: "127.0.0.1".to_string(),
            port: 5432,
            timeout: None,
            frequency: None,
        }
    );
    let json = serde_json::to_value(&check).expect("the check serializes");
    assert_eq!(
        json,
        serde_json::json!({"port": {"host": "127.0.0.1", "port": 5432}}),
        "{json}"
    );
    // The refusal's phrase names the address — the gate refusal
    // renders "postgres: waiting for 127.0.0.1:5432 to listen".
    assert_eq!(check.describe(), "waiting for 127.0.0.1:5432 to listen");
    assert_eq!(
        check.timeout(),
        DEFAULT_CHECK_TIMEOUT,
        "the window falls to the shared default"
    );
    // Explicit spellings parse and render.
    let explicit: Check =
        serde_json::from_str(r#"{"port": {"host": "127.0.0.1", "port": 5432, "timeout": 5}}"#)
            .expect("the explicit probe parses");
    assert_eq!(explicit.timeout(), Duration::from_secs(5));
    assert_eq!(
        serde_json::to_value(&explicit).expect("serializes"),
        serde_json::json!({
            "port": {
                "host": "127.0.0.1",
                "port": 5432,
                "timeout": "5s",
            }
        }),
        "the emission is the humanized form"
    );
    // Junk refuses: a negative port is not a port, an unknown
    // field inside the probe is a typo, a missing host probes
    // nothing, and a bare payload is not the method's shape.
    assert!(
        serde_json::from_str::<Check>(r#"{"port": {"host": "h", "port": -1}}"#).is_err(),
        "ports are unsigned"
    );
    assert!(
        serde_json::from_str::<Check>(r#"{"port": {"host": "h", "port": 1, "udp": true}}"#)
            .is_err(),
        "the check connects TCP, not UDP"
    );
    assert!(
        serde_json::from_str::<Check>(r#"{"port": {"port": 1}}"#).is_err(),
        "the host is required"
    );
    assert!(
        serde_json::from_str::<Check>(r#"{"port": "127.0.0.1:5432"}"#).is_err(),
        "the payload is the probe's struct, not a bare string"
    );
}

#[test]
fn the_uds_probe_parses_the_path_and_defaults_the_window() {
    // The uds probe's shape: the method key carries the probe's
    // own struct — the path required, the verdict window
    // optional. Unset fields are SKIPPED on the wire: the
    // round-trip carries only what the author spelled.
    let check: Check =
        serde_json::from_str(r#"{"uds": {"path": "/tmp/pg.sock"}}"#).expect("the probe parses");
    assert_eq!(
        check,
        Check::Uds {
            path: "/tmp/pg.sock".to_string(),
            timeout: None,
            frequency: None,
        }
    );
    let json = serde_json::to_value(&check).expect("the check serializes");
    assert_eq!(
        json,
        serde_json::json!({"uds": {"path": "/tmp/pg.sock"}}),
        "{json}"
    );
    // The refusal's phrase names the path — the gate refusal
    // renders "postgres: waiting for /tmp/pg.sock to listen".
    assert_eq!(check.describe(), "waiting for /tmp/pg.sock to listen");
    assert_eq!(
        check.timeout(),
        DEFAULT_CHECK_TIMEOUT,
        "the window falls to the shared default"
    );
    // Explicit spellings parse and render.
    let explicit: Check =
        serde_json::from_str(r#"{"uds": {"path": "/tmp/pg.sock", "timeout": 5}}"#)
            .expect("the explicit probe parses");
    assert_eq!(explicit.timeout(), Duration::from_secs(5));
    assert_eq!(
        serde_json::to_value(&explicit).expect("serializes"),
        serde_json::json!({
            "uds": {
                "path": "/tmp/pg.sock",
                "timeout": "5s",
            }
        }),
        "the emission is the humanized form"
    );
    // Junk refuses: an unknown field inside the probe is a typo,
    // a missing path probes nothing, and a bare payload is not
    // the method's shape.
    assert!(
        serde_json::from_str::<Check>(r#"{"uds": {"path": "/tmp/pg.sock", "host": "h"}}"#).is_err(),
        "the probe takes path/timeout, not a host"
    );
    assert!(
        serde_json::from_str::<Check>(r#"{"uds": {"timeout": 5}}"#).is_err(),
        "the path is required"
    );
    assert!(
        serde_json::from_str::<Check>(r#"{"uds": "/tmp/pg.sock"}"#).is_err(),
        "the payload is the probe's struct, not a bare string"
    );
}
