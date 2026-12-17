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
//! real `decode_output` + the client's seat (the monitor's own
//! subscription loop since 129: a terminal on its owner, the bytes
//! handed to it), the new face is `Client::octet`'s raw bytes handed
//! to the same seat. The harness owns only the feed loop, as the
//! consumers' loops do.
//!
//! THE ACCOUNTING NEEDS NO TOOL: `libc::getrusage` deltas —
//! `RUSAGE_CHILDREN` across the daemon's life (read after its reaping,
//! and holding the flood's own CPU too: the daemon reaps `yes`, and a
//! reaped child's clock folds into its parent's), `RUSAGE_SELF` across
//! the consumer's window; the bytes handed to the seat are counted, and
//! the chunks they arrived in. THE SERIAL LAW: children usage sums EVERY
//! reaped child, so two daemons alive at once would poison each
//! other's deltas — the world lock holds one daemon at a time, and
//! the socket paths stay per-scenario (a shared temp dir per pid).
//!
//! THE FLOOR'S THREADS (128): `getrusage` says what the daemon spent,
//! not who spent it — and not even whose: the whole-life delta holds
//! the flood's own CPU beside the daemon's. The floor reads
//! `/proc/<pid>/task/*/stat` a thread at a time — Linux's, the rig's —
//! at the raise, at both ends of the window and to the exit's door,
//! and attributes the daemon's whole life: the raise (exec to the
//! flood alive); the window by thread name — the pump; the screen's
//! owning thread, where the engine sits since the swap; the rest, each
//! by its own name; the daemon's own reap; and what the whole life
//! holds beyond the daemon's own threads, which is its children's,
//! folded in at the reap — the flood itself. A number that is not the
//! pump's is attributed, never folded into "the parse". Every table is
//! printed beside 125's sealed numbers — the "before", kept here as
//! the ledger's seal wrote them — and with the chunks the consumer's
//! bytes arrived in: the transport's grain, without which a per-chunk
//! cost reads as a per-byte one.

use std::path::Path;
use std::path::PathBuf;
use std::time::Duration;
use std::time::Instant;

use crate::COLS;
use crate::ROWS;
use crate::SCROLLBACK_CAPACITY;
use crate::ThreadDelta;
use crate::cpu_seconds;
use crate::thread_split;
use crate::threads;
use crate::tick_s;
use bytes::Bytes;
use necroproc::entity::PresetName;
use necroproc::entity::ProcessName;
use necroproc::entity::State;
use necroproc::rpc::Client;
use necroproc::screen::terminals::Id;
use necroproc::screen::terminals::Terminals;
use necroproc::wire::PinRequest;
use necroproc::wire::PinResponse;
use necroproc::wire::ProcessesSnapshot;
use necroproc::wire::sse::OUTPUT_EVENT;
use necroproc::wire::sse::SNAPSHOT_EVENT;
use necroproc::wire::sse::decode_output;
use necroproc::wire::stream::output_route;
use std::sync::Arc;
use tokio_stream::StreamExt;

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
/// it; (2) the old route, history asked, into the seat; (3) the new
/// route, history asked, into the seat; (4) the new route, live
/// only, discarded.
#[derive(Clone, Copy, PartialEq, Eq)]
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

    /// 125's sealed number for the scenario's own headline — the
    /// "before" this table is read beside. The ledger's, as the seal of
    /// 125 wrote them; they move only at a seal.
    fn sealed_125(self) -> &'static str {
        match self {
            Scenario::Floor => "4.03–4.18 daemon_s",
            Scenario::OldHistory => "0.0512 cons_s/mib",
            Scenario::NewHistory => "0.0488 cons_s/mib",
            Scenario::NewLive => "0.0012 cons_s/mib",
        }
    }

    /// Whether the run reads the daemon's threads: the floor alone —
    /// the daemon's own share, with no consumer over it.
    fn reads_threads(self) -> bool {
        matches!(self, Scenario::Floor)
    }
}

/// The daemon's threads across the floor's window (128): each one's
/// CPU, the largest share first; what the raise had spent by the
/// window's start, and what every thread had spent at the exit's door
/// — the daemon's own whole CPU, read where the children accounting
/// cannot reach. What the reap's whole life holds beyond that is the
/// children's, folded in.
#[derive(Debug, Default)]
struct Threads {
    pid: u32,
    /// The daemon's CPU across its threads when the window opened —
    /// the raise's span, exec to the flood alive.
    raised_s: f64,
    movers: Vec<ThreadDelta>,
    vanished: Vec<u32>,
    /// The daemon's CPU across its threads at its last reading before
    /// the exit — `None` where nothing was read.
    at_exit_s: Option<f64>,
}

impl Threads {
    /// The window's own share: its threads' deltas summed.
    fn window_s(&self) -> f64 {
        self.movers.iter().map(|mover| mover.cpu_s).sum()
    }
}

/// One run's row: the daemon's CPU across its whole life (raise →
/// flood → reap), the consumer's CPU across its window, the bytes fed
/// to the seat and the chunks they arrived in (none on the floor),
/// the window's real elapsed span — and, on the floor, the daemon's
/// threads across the window.
struct Row {
    scenario: &'static str,
    run: usize,
    daemon_cpu_s: f64,
    consumer_cpu_s: f64,
    bytes: u64,
    chunks: usize,
    elapsed_s: f64,
    sealed_125: &'static str,
    threads: Threads,
}

impl Row {
    fn mib(&self) -> f64 {
        self.bytes as f64 / (1024.0 * 1024.0)
    }

    /// Consumer CPU per MiB fed — the headline number: the old face
    /// pays framing parse + base64 decode + the seat (the hand-off and
    /// the engine's parse on the owner), the new face pays the seat
    /// alone (live-only pays neither).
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

    /// The mean chunk the consumer's bytes arrived in, KiB — the
    /// transport's grain: a smaller chunk is more message a byte, and
    /// a per-chunk cost reads as a per-byte one. None with no bytes.
    fn mean_chunk_kib(&self) -> Option<f64> {
        (self.chunks > 0).then(|| self.bytes as f64 / self.chunks as f64 / 1024.0)
    }
}

// ---- THE WORLD ----

/// One world per run: the scratch dir (the guard cleans through a
/// failing assert), the fresh daemon (the shared spawn law — scrubbed
/// env, own process group), the flood pinned and alive. The drop
/// reaps the daemon FIRST (declaration order), so the caller's
/// `RUSAGE_CHILDREN` delta is exactly this daemon's life.
struct World {
    /// Held for its drop — the reap — and read for the daemon's pid:
    /// the floor's thread table names its threads by it.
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
                "server:\n  socket: {}\n  rows: {}\n  cols: {}\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: flood\n    cmd: /usr/bin/yes\n",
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

// ---- THE CONSUMERS (the product's own loops; the harness owns only
// the feed loop, as the consumers' loops do) ----

/// What a consumer took across its window: its CPU seconds, the bytes,
/// and the chunks they arrived in.
#[derive(Clone, Copy, Default)]
struct Fed {
    cpu_s: f64,
    bytes: u64,
    chunks: usize,
}

/// The client's seat (129): the product's own consumer — one owner
/// thread, the bytes handed to it as the monitor's subscription loop
/// hands them (`src/tui/monitor/stream.rs`). The hand-off is the
/// product's: a full queue waits for the room.
struct Seat {
    terminals: Arc<Terminals>,
    id: Id,
}

impl Seat {
    /// A terminal at the shared geometry under the daemon's byte cap.
    fn born() -> Self {
        let terminals = Arc::new(Terminals::spawn());
        let id = terminals.birth(ROWS.get(), COLS.get(), SCROLLBACK_CAPACITY);
        Self { terminals, id }
    }

    fn feed(&self, bytes: Bytes) {
        assert!(
            self.terminals.feed(self.id, bytes),
            "the owner takes the bytes"
        );
    }

    /// The window's ask: the owner answers only after every byte handed
    /// before it is parsed (the queue's order) — the drain before the
    /// clock is read.
    fn settled(&self) {
        self.terminals
            .window(self.id, None)
            .expect("the owner answers a window");
    }
}

/// The OLD face: the monitor's own subscription loop
/// (`src/tui/monitor/stream.rs`) — the real `SseStream`'s events
/// through the real `decode_output`, the payload handed to the seat
/// the way the product's SSE adapter hands it (a copy into a `Bytes`).
async fn consume_old(socket: &Path, window: Duration) -> Fed {
    let client = Client::bind(socket).expect("bind the client");
    let route = "/sse/output/flood?history=true";
    let mut stream = client.sse(route).await.expect("subscribe the old route");
    let seat = Seat::born();
    let started = Instant::now();
    let before = cpu_seconds(libc::RUSAGE_SELF);
    let mut fed = Fed::default();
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
        fed.bytes += payload.as_slice().len() as u64;
        fed.chunks += 1;
        seat.feed(Bytes::from(payload.as_slice().to_vec()));
    }
    seat.settled();
    fed.cpu_s = cpu_seconds(libc::RUSAGE_SELF) - before;
    fed
}

/// The NEW face: `Client::octet`'s raw byte stream handed to the same
/// seat, the `Bytes` moved whole (history asked → the snapshot rides
/// first, verbatim). With `parse` off the bytes are counted and
/// discarded — the live-only scenario, the new face's floor.
async fn consume_new(socket: &Path, route: &str, parse: bool, window: Duration) -> Fed {
    let client = Client::bind(socket).expect("bind the client");
    let mut body = client.octet(route).await.expect("open the tape");
    let seat = Seat::born();
    let started = Instant::now();
    let before = cpu_seconds(libc::RUSAGE_SELF);
    let mut fed = Fed::default();
    while started.elapsed() < window {
        let Some(chunk) = body.next().await else {
            panic!("the new route's body ended inside the window ({route})");
        };
        let chunk = chunk.expect("the tape reads");
        fed.bytes += chunk.len() as u64;
        fed.chunks += 1;
        if parse {
            seat.feed(chunk);
        }
    }
    seat.settled();
    fed.cpu_s = cpu_seconds(libc::RUSAGE_SELF) - before;
    fed
}

/// A reading's CPU, in seconds: its threads' ticks summed.
fn cpu_of(reading: &[crate::ThreadCpu]) -> f64 {
    let ticks: u64 = reading.iter().map(|thread| thread.ticks).sum();
    ticks as f64 * tick_s()
}

/// The floor's reap, the reader beside it: the signal the shared
/// `Daemon` drop would send (the group's SIGINT), then the daemon's
/// threads read until the exit's door — a process stands in `/proc`
/// until it is reaped, its threads gone to zombies (`Z`), their clocks
/// final — and the readings folded, so a thread that leaves before the
/// main one keeps its last clock. The daemon's own whole CPU is handed
/// back; the drop that follows finds the daemon gone and only reaps it.
fn reap_beside(pid: u32, since: Vec<crate::ThreadCpu>) -> f64 {
    let mut last = crate::LastReading::default();
    last.fold(&since);
    necroproc::util::signal::signal_group(pid, libc::SIGINT);
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        assert!(
            Instant::now() < deadline,
            "the bench daemon never stood as a zombie under the harness's SIGINT"
        );
        std::thread::sleep(Duration::from_millis(2));
        let now = threads(pid);
        if !now.is_empty() {
            last.fold(&now);
        }
        if now.is_empty() || now.iter().all(|thread| thread.state == 'Z') {
            return last.cpu_s();
        }
    }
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

    // The floor reads the daemon's threads at the raise and at the
    // window's end (the reader and its law live in the target's root):
    // the first read is the raise's own cost and the window's opening
    // clock both, and what follows the window is read by difference
    // from the daemon's whole life.
    let at_raise = scenario
        .reads_threads()
        .then(|| threads(world.daemon.pid()));
    let started = Instant::now();
    let fed = match scenario {
        // The floor: the flood with no subscriber — the harness just
        // holds the window open while the daemon parses alone.
        Scenario::Floor => {
            tokio::time::sleep(window).await;
            Fed::default()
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
    // The window's end is read once, for two ends: the split across the
    // window, and the seed of the reap's reading.
    let at_window_end = scenario
        .reads_threads()
        .then(|| threads(world.daemon.pid()));
    let mut row_threads = at_raise.zip(at_window_end.as_deref()).map_or_else(
        Threads::default,
        |(at_raise, at_window_end)| {
            let split = thread_split(&at_raise, at_window_end, tick_s());
            Threads {
                pid: world.daemon.pid(),
                raised_s: cpu_of(&at_raise),
                movers: split.movers,
                vanished: split.vanished,
                at_exit_s: None,
            }
        },
    );

    // THE FLOOR REAPS WITH THE READER BESIDE IT: the harness's own
    // signal, then the daemon's threads read to the exit's door.
    let at_exit = at_window_end.map(|since| reap_beside(world.daemon.pid(), since));

    // Reap FIRST — the delta must hold only this daemon's life (the
    // floor's daemon is at its exit's door already, and only the reap
    // is left to it).
    drop(world);
    let daemon_cpu_s = cpu_seconds(libc::RUSAGE_CHILDREN) - children_before;
    row_threads.at_exit_s = at_exit;

    Row {
        scenario: scenario.label(),
        run: 0,
        daemon_cpu_s,
        consumer_cpu_s: fed.cpu_s,
        bytes: fed.bytes,
        chunks: fed.chunks,
        elapsed_s,
        sealed_125: scenario.sealed_125(),
        threads: row_threads,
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

/// The table: CPU seconds per process, the bytes and the chunks they
/// arrived in, CPU seconds per MiB, elapsed — per run, each row beside
/// 125's sealed number for its headline — and under the floor's, the
/// daemon's life in three spans: the raise, the window by thread, and
/// what follows.
fn print_table(rows: &[Row]) {
    println!(
        "\n{} — {RUNS} runs × {} s",
        rows[0].scenario,
        WINDOW.as_secs()
    );
    println!(
        "{:>4} {:>10} {:>12} {:>7} {:>7} {:>9} {:>12} {:>16} {:>10}  125's seal",
        "run",
        "daemon_s",
        "consumer_s",
        "mib",
        "chunks",
        "chunk_kib",
        "daemon_s/mib",
        "consumer_s/mib",
        "elapsed_s"
    );
    for row in rows {
        let chunk_kib = row
            .mean_chunk_kib()
            .map_or("—".to_owned(), |kib| format!("{kib:.2}"));
        println!(
            "{:>4} {:>10.3} {:>12.3} {:>7.2} {:>7} {:>9} {:>12.4} {:>16.4} {:>10.2}  {}",
            row.run,
            row.daemon_cpu_s,
            row.consumer_cpu_s,
            row.mib(),
            row.chunks,
            chunk_kib,
            row.daemon_per_mib(),
            row.consumer_per_mib(),
            row.elapsed_s,
            row.sealed_125
        );
    }
    if rows[0].scenario == Scenario::Floor.label() {
        for row in rows {
            print_threads(row);
        }
    }
}

/// The daemon's whole life, attributed, for one floor run: the raise
/// (exec to the flood alive); the window, a line a thread, the largest
/// share first; the daemon's own reap, from the window's end to the
/// exit's door; and what the whole life holds beyond the daemon's own
/// threads — its children's CPU, folded in at the reap: the flood
/// itself.
fn print_threads(row: &Row) {
    let run = row.run;
    let threads = &row.threads;
    if threads.movers.is_empty() && threads.vanished.is_empty() {
        println!(
            "  run {run}: the daemon's threads — none read (the per-thread table is Linux's, read from /proc)"
        );
        return;
    }
    println!(
        "  run {run}: the daemon's {:.3} s of CPU across its whole life, attributed (pid {}; CPU s, user + sys)",
        row.daemon_cpu_s, threads.pid
    );
    println!(
        "  the raise, exec to the flood alive: {:.3} s",
        threads.raised_s
    );
    println!(
        "  the window, by thread ({} threads; the kernel cuts a name at fifteen bytes):",
        threads.movers.len()
    );
    println!("  {:>8} {:<20} {:>8}", "tid", "name", "cpu_s");
    for mover in &threads.movers {
        let note = if mover.tid == threads.pid {
            "  (the main thread)"
        } else {
            ""
        };
        println!(
            "  {:>8} {:<20} {:>8.3}{note}",
            mover.tid, mover.name, mover.cpu_s
        );
    }
    let window = threads.window_s();
    println!(
        "  the window's threads sum to {window:.3} s — {:.2} of a core across it",
        window / WINDOW.as_secs_f64()
    );
    let Some(at_exit) = threads.at_exit_s else {
        println!("  the exit's door — not read on this system");
        return;
    };
    println!(
        "  after the window, the daemon's own reap (to the exit's door, by difference): {:.3} s",
        (at_exit - threads.raised_s - window).max(0.0)
    );
    println!(
        "  the daemon's own CPU at the exit's door: {at_exit:.3} s of its {:.3} s — the rest, {:.3} s, is its children's, folded in at the reap: the flood itself",
        row.daemon_cpu_s,
        row.daemon_cpu_s - at_exit
    );
    if !threads.vanished.is_empty() {
        println!(
            "  ended inside the window: {:?} — their share rides the reap's line, not another thread's",
            threads.vanished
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
        chunks: 64,
        elapsed_s: 1.0,
        sealed_125: "—",
        threads: Threads::default(),
    };
    assert_eq!(row.mib(), 2.0);
    assert_eq!(row.consumer_per_mib(), 0.25, "0.5 s over 2 MiB");
    assert_eq!(row.daemon_per_mib(), 0.5, "1.0 s over 2 MiB");
    assert_eq!(row.mean_chunk_kib(), Some(32.0), "2 MiB in 64 chunks");

    let byteless = Row {
        scenario: "floor (no subscriber)",
        run: 1,
        daemon_cpu_s: 1.0,
        consumer_cpu_s: 0.0,
        bytes: 0,
        chunks: 0,
        elapsed_s: 1.0,
        sealed_125: Scenario::Floor.sealed_125(),
        threads: Threads::default(),
    };
    assert_eq!(byteless.consumer_per_mib(), 0.0, "no bytes, no rate");
    assert_eq!(byteless.daemon_per_mib(), 0.0);
    assert_eq!(byteless.mean_chunk_kib(), None, "no chunks, no mean");
    assert_eq!(mib, 1_048_576.0);

    // THE WHOLE LIFE, ATTRIBUTED: the raise and the window are read;
    // the daemon's own reap is the difference up to the exit's door;
    // and the rest of the whole life is its children's, folded in at
    // the reap. The four are the whole life, to the tick.
    let threads = Threads {
        pid: 7,
        raised_s: 0.4,
        movers: vec![
            ThreadDelta {
                tid: 9,
                name: "screen:flood".to_owned(),
                cpu_s: 0.7,
            },
            ThreadDelta {
                tid: 8,
                name: "pump:flood".to_owned(),
                cpu_s: 0.8,
            },
        ],
        vanished: Vec::new(),
        at_exit_s: Some(2.0),
    };
    let floor = Row {
        daemon_cpu_s: 3.1,
        threads,
        ..byteless
    };
    let window = floor.threads.window_s();
    assert!((window - 1.5).abs() < 1e-9, "the window's share: {window}");
    let at_exit = floor
        .threads
        .at_exit_s
        .expect("the floor reads the exit's door");
    let own_reap = at_exit - floor.threads.raised_s - window;
    assert!(
        (own_reap - 0.1).abs() < 1e-9,
        "the daemon's own reap: {own_reap}"
    );
    let children = floor.daemon_cpu_s - at_exit;
    assert!(
        (children - 1.1).abs() < 1e-9,
        "the children's share: {children}"
    );
    assert!(
        (floor.threads.raised_s + window + own_reap + children - floor.daemon_cpu_s).abs() < 1e-9,
        "the four shares are the whole life"
    );

    // 125's seal rides every scenario's row, and the floor alone reads
    // the daemon's threads.
    for (scenario, sealed) in [
        (Scenario::Floor, "4.03–4.18 daemon_s"),
        (Scenario::OldHistory, "0.0512 cons_s/mib"),
        (Scenario::NewHistory, "0.0488 cons_s/mib"),
        (Scenario::NewLive, "0.0012 cons_s/mib"),
    ] {
        assert_eq!(scenario.sealed_125(), sealed, "{}", scenario.label());
        assert_eq!(
            scenario.reads_threads(),
            scenario == Scenario::Floor,
            "{}",
            scenario.label()
        );
    }
}
