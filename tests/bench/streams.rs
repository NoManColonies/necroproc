//! The output routes, measured (125): ONE harness joins the tree, no
//! product code moves. Both routes live in one binary after 124, so
//! "before" and "after" are the old route and the new route on the
//! SAME daemon, the same day — no second build. The motivation is CPU
//! per byte: the double encoding (the daemon's base64 + the SSE
//! framing, the client's parse of both) has a cost nobody has read —
//! every claim before this harness was a reading of code, nothing was
//! measured.
//!
//! THE WORLD: one world per run — a scratch config, a fresh daemon
//! (reaped at the run's end, because the accounting needs it), one
//! pinned process flooding its PTY. THE FLOOD IS `yes`: a line per
//! write, the worst case, present on both sides of the container
//! line. THE CONSUMERS ARE THE PRODUCT'S OWN, in-process through the
//! lib — the old face is `Client::sse` + the real `SseStream` + the
//! real `decode_output` + a vt100 parser (the monitor's own
//! subscription loop), the new face is `Client::octet`'s raw bytes
//! into the same parser. The harness owns only the feed loop, as the
//! consumers' loops do.
//!
//! THE ACCOUNTING NEEDS NO TOOL: `libc::getrusage` deltas —
//! `RUSAGE_CHILDREN` across the daemon's life (read after its reaping),
//! `RUSAGE_SELF` across the consumer's window; the bytes fed to the
//! parser are counted. THE SERIAL LAW: children usage sums EVERY
//! reaped child, so two daemons alive at once would poison each
//! other's deltas — the world lock holds one daemon at a time, and
//! the socket paths stay per-scenario (a shared temp dir per pid).

use std::path::Path;
use std::path::PathBuf;
use std::time::Duration;
use std::time::Instant;

use necroproc::entity::PresetName;
use necroproc::entity::ProcessName;
use necroproc::entity::State;
use necroproc::rpc::Client;
use necroproc::wire::PinRequest;
use necroproc::wire::PinResponse;
use necroproc::wire::ProcessesSnapshot;
use necroproc::wire::sse::OUTPUT_EVENT;
use necroproc::wire::sse::SNAPSHOT_EVENT;
use necroproc::wire::sse::decode_output;
use necroproc::wire::stream::output_route;
use tokio_stream::StreamExt;
use vt100::Parser;

/// The screen the daemon serves and the consumer parses — one shape,
/// both halves read it (the config below is the same truth).
const ROWS: std::num::NonZeroU16 = std::num::NonZeroU16::new(24).expect("rows never zero");
const COLS: std::num::NonZeroU16 = std::num::NonZeroU16::new(80).expect("cols never zero");
const SCROLLBACK: usize = 1000;

/// One measuring window per run; three runs per scenario. Long enough
/// that the raise's boot noise drowns, short enough that four
/// scenarios stay a coffee.
const WINDOW: Duration = Duration::from_secs(3);
const RUNS: usize = 3;

/// THE SERIAL LAW's seat: one daemon in the world at a time (see the
/// module doc — the children accounting is a process-global sum). The
/// guard is HELD across the run's awaits deliberately — a run is
/// raise → window → reap, one indivisible accounting span — so the
/// lock is tokio's own (the async-aware type that is meant to be held
/// across them).
static WORLD: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// The scenarios, each a fixed window: (1) the floor — the flood with
/// no subscriber, the daemon's own parse sitting under every row after
/// it; (2) the old route, history asked, into the parser; (3) the new
/// route, history asked, into the parser; (4) the new route, live
/// only, discarded.
#[derive(Clone, Copy)]
enum Scenario {
    Floor,
    OldHistory,
    NewHistory,
    NewLive,
}

impl Scenario {
    /// The temp dir's tag — per-scenario, so parallel measuring tests
    /// never share a socket path.
    fn tag(self) -> &'static str {
        match self {
            Scenario::Floor => "floor",
            Scenario::OldHistory => "old-history",
            Scenario::NewHistory => "new-history",
            Scenario::NewLive => "new-live",
        }
    }

    /// The table's word for the scenario.
    fn label(self) -> &'static str {
        match self {
            Scenario::Floor => "floor (no subscriber)",
            Scenario::OldHistory => "old route + history",
            Scenario::NewHistory => "new route + history",
            Scenario::NewLive => "new route, live only",
        }
    }
}

/// One run's row: the daemon's CPU across its whole life (raise →
/// flood → reap), the consumer's CPU across its window, the bytes fed
/// to the parser (none on the floor), the window's real elapsed span.
struct Row {
    scenario: &'static str,
    run: usize,
    daemon_cpu_s: f64,
    consumer_cpu_s: f64,
    bytes: u64,
    elapsed_s: f64,
}

impl Row {
    fn mib(&self) -> f64 {
        self.bytes as f64 / (1024.0 * 1024.0)
    }

    /// Consumer CPU per MiB fed — the headline number: the old face
    /// pays framing parse + base64 decode + vt100, the new face pays
    /// vt100 alone (live-only pays neither).
    fn consumer_per_mib(&self) -> f64 {
        if self.bytes == 0 {
            return 0.0; // no bytes, no rate — no division bomb
        }
        self.consumer_cpu_s / self.mib()
    }

    /// Daemon CPU per MiB produced — the encode side of the ledger
    /// (the old face base64s per subscriber; the new face writes raw).
    fn daemon_per_mib(&self) -> f64 {
        if self.bytes == 0 {
            return 0.0;
        }
        self.daemon_cpu_s / self.mib()
    }
}

// ---- THE WORLD ----

/// One world per run: the scratch dir (the guard cleans through a
/// failing assert), the fresh daemon (the shared spawn law — scrubbed
/// env, own process group), the flood pinned and alive. The drop
/// reaps the daemon FIRST (declaration order), so the caller's
/// `RUSAGE_CHILDREN` delta is exactly this daemon's life.
struct World {
    /// Held for its drop — the reap — never read.
    #[allow(dead_code)]
    daemon: crate::common::Daemon,
    socket: PathBuf,
    _dir: crate::common::TempDir,
}

impl World {
    /// Raise one world: config on disk, daemon spawned, socket
    /// accepted, the flood pinned and alive.
    async fn raise(tag: &str) -> World {
        let dir = crate::common::temp_e2e_dir(&format!("necrobench-{tag}-"));
        let socket = dir.join("daemon.sock");
        let config = dir.join("necroproc.yaml");
        // THE FLOOD: `yes` through the PTY — a line per write, the
        // worst case. The screen is the shared shape (the constants).
        std::fs::write(
            &config,
            format!(
                "server:\n  socket: {}\n  rows: {}\n  cols: {}\n  scrollback: {SCROLLBACK}\n\nprocesses:\n  - name: flood\n    cmd: /usr/bin/yes\n",
                socket.display(),
                ROWS.get(),
                COLS.get()
            ),
        )
        .expect("write the bench config");

        let mut command = crate::common::spawn_daemon(&config, &[]);
        let daemon = crate::common::Daemon::spawn(&mut command);
        assert!(
            crate::common::wait_for_socket(&socket),
            "the bench daemon bound"
        );

        let world = World {
            daemon,
            socket: socket.clone(),
            _dir: dir,
        };
        let client = Client::bind(&socket).expect("bind the client");
        pin_and_wait_alive(&client, "flood").await;
        world
    }
}

/// The pin verb through the real client, then the alive gate — the
/// daemon never auto-raises at boot; the world must pin its flood.
async fn pin_and_wait_alive(client: &Client, name: &str) {
    let request = PinRequest {
        names: vec![ProcessName::new(name.to_owned())],
        // No preset named — each root selects its default-pin preset.
        preset: Option::<PresetName>::None,
        categories: Vec::new(),
    };
    client
        .post_json::<PinRequest, PinResponse>("/pin", &request)
        .await
        .expect("the pin verb lands");
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        let snapshot: ProcessesSnapshot = client.get_json("/processes").await.expect("snapshot");
        if snapshot
            .processes
            .iter()
            .any(|p| p.name.as_str() == name && p.state == State::Alive)
        {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "{name} never came alive in the bench world"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

// ---- THE ACCOUNTING ----

/// The accumulated CPU (user + sys, seconds) of one `getrusage`
/// bucket. `RUSAGE_SELF` brackets a consumer's window;
/// `RUSAGE_CHILDREN` across a raise-and-reap is that daemon's whole
/// life. THE FLOOD CHILD DOES NOT FOLD IN: `yes` dies with the group
/// signal, reparented and reaped by init — the delta reads the
/// daemon's parse cost, which is the point.
fn cpu_seconds(which: libc::c_int) -> f64 {
    unsafe {
        let mut usage: libc::rusage = std::mem::zeroed();
        assert_eq!(libc::getrusage(which, &mut usage), 0, "getrusage reads");
        let user = usage.ru_utime.tv_sec as f64 + usage.ru_utime.tv_usec as f64 / 1_000_000.0;
        let sys = usage.ru_stime.tv_sec as f64 + usage.ru_stime.tv_usec as f64 / 1_000_000.0;
        user + sys
    }
}

// ---- THE CONSUMERS (the product's own loops; the harness owns only
// the feed loop, as the consumers' loops do) ----

/// The OLD face: the monitor's own subscription loop
/// (`src/tui/monitor/stream.rs`) — the real `SseStream`'s events
/// through the real `decode_output`, payload bytes into the vt100
/// parser. Returns (consumer CPU seconds, bytes fed to the parser).
async fn consume_old(socket: &Path, window: Duration) -> (f64, u64) {
    let client = Client::bind(socket).expect("bind the client");
    let route = "/sse/output/flood?history=true";
    let mut stream = client.sse(route).await.expect("subscribe the old route");
    let mut parser = Parser::new(ROWS, COLS, SCROLLBACK);
    let started = Instant::now();
    let before = cpu_seconds(libc::RUSAGE_SELF);
    let mut bytes = 0u64;
    while started.elapsed() < window {
        let Some(event) = stream.next().await else {
            panic!("the old route's body ended inside the window");
        };
        let event = event.expect("the old route's stream reads");
        let payload = match event.name.as_str() {
            SNAPSHOT_EVENT | OUTPUT_EVENT => {
                decode_output(&event.data).expect("the frame's data decodes")
            }
            // Unknown names ride for forward compatibility — the
            // monitor's law.
            _ => continue,
        };
        bytes += payload.as_slice().len() as u64;
        parser.process(payload.as_slice());
    }
    (cpu_seconds(libc::RUSAGE_SELF) - before, bytes)
}

/// The NEW face: `Client::octet`'s raw byte stream into the same
/// parser (history asked → the snapshot rides first, verbatim). With
/// `parse` off the bytes are counted and discarded — the live-only
/// scenario, the new face's floor. Returns (consumer CPU seconds,
/// bytes read).
async fn consume_new(socket: &Path, route: &str, parse: bool, window: Duration) -> (f64, u64) {
    let client = Client::bind(socket).expect("bind the client");
    let mut body = client.octet(route).await.expect("open the tape");
    let mut parser = Parser::new(ROWS, COLS, SCROLLBACK);
    let started = Instant::now();
    let before = cpu_seconds(libc::RUSAGE_SELF);
    let mut bytes = 0u64;
    while started.elapsed() < window {
        let Some(chunk) = body.next().await else {
            panic!("the new route's body ended inside the window ({route})");
        };
        let chunk = chunk.expect("the tape reads");
        bytes += chunk.len() as u64;
        if parse {
            parser.process(&chunk);
        }
    }
    (cpu_seconds(libc::RUSAGE_SELF) - before, bytes)
}

// ---- THE RUNS ----

/// One run: the world raised under the serial lock, the scenario's
/// window measured, the daemon reaped, the delta read. The row's run
/// number is filled by the caller (the lock is held for the run's
/// whole span — the accounting sees one daemon at a time).
async fn measure(scenario: Scenario, window: Duration) -> Row {
    let _serial = WORLD.lock().await;
    let children_before = cpu_seconds(libc::RUSAGE_CHILDREN);
    let world = World::raise(scenario.tag()).await;

    let started = Instant::now();
    let (consumer_cpu_s, bytes) = match scenario {
        // The floor: the flood with no subscriber — the harness just
        // holds the window open while the daemon parses alone.
        Scenario::Floor => {
            tokio::time::sleep(window).await;
            (0.0, 0)
        }
        Scenario::OldHistory => consume_old(&world.socket, window).await,
        Scenario::NewHistory => {
            consume_new(
                &world.socket,
                &format!("{}?history=true", output_route("flood")),
                true,
                window,
            )
            .await
        }
        Scenario::NewLive => {
            consume_new(&world.socket, &output_route("flood"), false, window).await
        }
    };
    let elapsed_s = started.elapsed().as_secs_f64();

    // Reap FIRST — the delta must hold only this daemon's life.
    drop(world);
    let daemon_cpu_s = cpu_seconds(libc::RUSAGE_CHILDREN) - children_before;

    Row {
        scenario: scenario.label(),
        run: 0,
        daemon_cpu_s,
        consumer_cpu_s,
        bytes,
        elapsed_s,
    }
}

/// Three runs of one scenario, numbered.
async fn run(scenario: Scenario) -> Vec<Row> {
    let mut rows = Vec::new();
    for run in 1..=RUNS {
        let mut row = measure(scenario, WINDOW).await;
        row.run = run;
        rows.push(row);
    }
    rows
}

/// The table: CPU seconds per process, CPU seconds per MiB, elapsed —
/// per run.
fn print_table(rows: &[Row]) {
    println!(
        "\n{} — {RUNS} runs × {} s",
        rows[0].scenario,
        WINDOW.as_secs()
    );
    println!(
        "{:>4} {:>10} {:>12} {:>10} {:>14} {:>16} {:>10}",
        "run", "daemon_s", "consumer_s", "mib", "daemon_s/mib", "consumer_s/mib", "elapsed_s"
    );
    for row in rows {
        println!(
            "{:>4} {:>10.3} {:>12.3} {:>10.2} {:>14.4} {:>16.4} {:>10.2}",
            row.run,
            row.daemon_cpu_s,
            row.consumer_cpu_s,
            row.mib(),
            row.daemon_per_mib(),
            row.consumer_per_mib(),
            row.elapsed_s
        );
    }
}

// ---- THE MEASURING TESTS (ignored — run them deliberately) ----

#[tokio::test]
#[ignore = "run deliberately: `just cargo test --release --test bench -- --ignored --nocapture`"]
async fn the_floor_the_flood_with_no_subscriber() {
    let rows = run(Scenario::Floor).await;
    print_table(&rows);
}

#[tokio::test]
#[ignore = "run deliberately: `just cargo test --release --test bench -- --ignored --nocapture`"]
async fn the_old_route_history_into_the_parser() {
    let rows = run(Scenario::OldHistory).await;
    print_table(&rows);
}

#[tokio::test]
#[ignore = "run deliberately: `just cargo test --release --test bench -- --ignored --nocapture`"]
async fn the_new_route_history_into_the_parser() {
    let rows = run(Scenario::NewHistory).await;
    print_table(&rows);
}

#[tokio::test]
#[ignore = "run deliberately: `just cargo test --release --test bench -- --ignored --nocapture`"]
async fn the_new_route_live_only_discarded() {
    let rows = run(Scenario::NewLive).await;
    print_table(&rows);
}

// ---- THE HARNESS'S OWN PINS (un-ignored — the battery carries them;
// the ignored tests skip there, and the skip is the assertion) ----

/// THE FLOOD'S SHAPE: the world raised, the new route's body carries
/// bytes through a half-second window — the flood source keeps
/// writing, so every scenario row after this pin measures a live
/// feed, never a silent daemon.
#[tokio::test]
async fn the_flood_source_keeps_writing() {
    let _serial = WORLD.lock().await;
    let world = World::raise("pin").await;

    let client = Client::bind(&world.socket).expect("bind the client");
    let route = output_route("flood");
    let mut body = client.octet(&route).await.expect("open the tape");
    let started = Instant::now();
    let mut bytes = 0u64;
    while started.elapsed() < Duration::from_millis(500) {
        let Some(chunk) = body.next().await else {
            panic!("the flood's body ended inside the pin window");
        };
        let chunk = chunk.expect("the tape reads");
        bytes += chunk.len() as u64;
    }
    assert!(
        bytes > 1_000,
        "the flood kept writing: only {bytes} bytes in 500 ms"
    );

    drop(body);
    drop(world);
}

/// THE RUSAGE READER's law: the deltas are nonnegative — and real
/// work grows the self clock, so a window bracketed around computation
/// measures computation.
#[test]
fn cpu_time_deltas_are_nonnegative_and_grow() {
    let before = cpu_seconds(libc::RUSAGE_SELF);
    let mut acc = 0u64;
    for i in 0..5_000_000u64 {
        acc = acc.wrapping_add(i.wrapping_mul(0x9E37_79B9_7F4A_7C15));
    }
    std::hint::black_box(acc);
    let after = cpu_seconds(libc::RUSAGE_SELF);
    assert!(after >= before, "the self clock never runs backwards");
    assert!(
        after > before,
        "real work moved the self clock: {before} → {after}"
    );

    // The children bucket: a no-op span never goes negative.
    let c0 = cpu_seconds(libc::RUSAGE_CHILDREN);
    let c1 = cpu_seconds(libc::RUSAGE_CHILDREN);
    assert!(c1 >= c0, "the children clock never runs backwards");
}

/// THE TABLE'S ARITHMETIC: per-MiB rates divide by MiB fed — and a
/// byteless row (the floor) reports a zero rate, not a division bomb.
#[test]
fn the_table_reports_per_mib() {
    let mib = 1024.0 * 1024.0;
    let row = Row {
        scenario: "pin",
        run: 1,
        daemon_cpu_s: 1.0,
        consumer_cpu_s: 0.5,
        bytes: 2 * 1024 * 1024,
        elapsed_s: 1.0,
    };
    assert_eq!(row.mib(), 2.0);
    assert_eq!(row.consumer_per_mib(), 0.25, "0.5 s over 2 MiB");
    assert_eq!(row.daemon_per_mib(), 0.5, "1.0 s over 2 MiB");

    let byteless = Row {
        scenario: "floor (no subscriber)",
        run: 1,
        daemon_cpu_s: 1.0,
        consumer_cpu_s: 0.0,
        bytes: 0,
        elapsed_s: 1.0,
    };
    assert_eq!(byteless.consumer_per_mib(), 0.0, "no bytes, no rate");
    assert_eq!(byteless.daemon_per_mib(), 0.0);
    assert_eq!(mib, 1_048_576.0);
}
