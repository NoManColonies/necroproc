//! poltergeist — a noisy test spirit for exercising the supervisor.
//!
//! Spawned only through test-config processes (everything goes through pin);
//! its flags let integration tests exercise PTY color preservation, env
//! layering, stdin wiring, the Ctrl-C → grace → SIGKILL ladder, and clean or
//! sudden deaths. Its health flags make it a check target too: an HTTP
//! endpoint answering `200 OK` on its route (`--http-healthcheck-port` +
//! `--http-healthcheck-route`), and served TCP (`--tcp-bind-port`) or Unix
//! (`--uds-bind-socket`) sockets that answer `ping` with `pong` — the
//! something-is-listening half of the port/UDS probes, with the socket file
//! deliberately outliving death (the exists-but-deaf trap). Timings make the
//! transitions testable: `--http-healthcheck-latency` is RESPONSE latency (a
//! slow endpoint for the probe's per-request timeout), and
//! `--tcp-bind-delay` / `--uds-bind-delay` hold the bind back — refused,
//! then listening. The timing knobs speak MILLISECONDS — one dialect with
//! `--stdout-every` / `--stderr-every` (the death timers
//! `--crash-after` / `--exit-after` still speak seconds).
//!
//! THE BLACKOUT FLAGS — the flap-maker for the continuous checks (the
//! flip file gives ONE transition; blackout gives PERIODIC flapping).
//! Each service takes an `--*-blackout-every` / `--*-blackout-for` MS
//! pair (both flags required together, and each pair requires its
//! base service flag). THE WINDOW LAW: the service's phase clock
//! starts ONE CYCLE IN — it is BORN SERVING, its first window opens
//! at `every` (never at boot, so a continuous check's first probe
//! meets a healthy endpoint and latches) — and the service is
//! blacked out iff the post-grace phase sits in the window:
//! `(elapsed - every) % every < for`. `for >= every` is a permanent
//! blackout (from the first window onward), `for = 0` never
//! blackouts. The three speak their own
//! dialects of down: the HTTP endpoint still ACCEPTS but answers
//! `503` on every path during the window (stateless — the phase is
//! computed per request against the service's start); the TCP and
//! UDS listeners GO DOWN for the window — connects REFUSE, the only
//! flap a connect probe can see — and rebind at the window's end
//! (the UDS socket file STAYS through the window: the mid-flap
//! exists-but-deaf trap; the rebind clears the stale path before it
//! binds). The http responder also carries the STALL pair
//! (`--http-healthcheck-slow-flip` + `--http-healthcheck-slow-ms`):
//! while the file exists each request thinks that long before
//! answering — a responder that latched fast and TURNED slow
//! mid-life, the continuous watch's per-probe timeout's double.
//!
//! Default behavior with no flags: hold forever, silent — except signal receipts, which are
//! **always reported before reacting**.
//!
//! No custom global allocator here: the daemon is the long-lived,
//! allocation-heavy role (jemalloc); a test spirit keeps the system one.

#[cfg(not(unix))]
compile_error!("poltergeist is unix-only: it reports Unix signals and runs behind PTYs.");

use std::io;
use std::io::Read as _;
use std::io::Write as _;
use std::process;
use std::thread;
use std::time::Duration;
use std::time::Instant;

use clap::Parser;
use necroproc::util::term::winsize_on;
use signal_hook::consts::SIGHUP;
use signal_hook::consts::SIGINT;
use signal_hook::consts::SIGTERM;
use signal_hook::consts::SIGWINCH;
use signal_hook::iterator::Signals;

/// A noisy spirit that haunts stdout and dies suddenly — the supervisor's
/// controllable test process.
#[derive(Debug, Parser)]
#[command(name = "poltergeist", version, about)]
struct Args {
    /// Text streamed to stdout (no streamer when absent)
    #[arg(long, value_name = "TEXT")]
    stdout_text: Option<String>,
    /// Milliseconds before each stdout line — the first included, so
    /// line N lands at N × every
    #[arg(long, default_value_t = 500, value_name = "MS")]
    stdout_every: u64,
    /// Number of stdout lines (0 = infinite)
    #[arg(long, default_value_t = 0, value_name = "N")]
    stdout_count: u64,
    /// Text streamed to stderr (no streamer when absent)
    #[arg(long, value_name = "TEXT")]
    stderr_text: Option<String>,
    /// Milliseconds before each stderr line — the first included,
    /// same law as --stdout-every
    #[arg(long, default_value_t = 500, value_name = "MS")]
    stderr_every: u64,
    /// Number of stderr lines (0 = infinite)
    #[arg(long, default_value_t = 0, value_name = "N")]
    stderr_count: u64,
    /// Wrap streamed output in ANSI SGR codes (receipts stay plain)
    #[arg(long)]
    color: bool,
    /// Append `--disk-write-bytes` to this file every
    /// `--disk-write-every` milliseconds — a real disk-writing child
    /// for the stats sampler's accumulated-IO proofs (each write is
    /// followed by `sync_data`, so the bytes reach the disk whatever
    /// the platform's IO accounting counts)
    #[arg(long, value_name = "PATH")]
    disk_write_file: Option<std::path::PathBuf>,
    /// Milliseconds between disk writes (default 100)
    #[arg(long, default_value_t = 100, value_name = "MS")]
    disk_write_every: u64,
    /// Bytes per disk write (default 4096)
    #[arg(long, default_value_t = 4096, value_name = "N")]
    disk_write_bytes: u64,
    /// Sleep this long, then die with --exit-code (default 1) — exercises Crashed
    #[arg(long, value_name = "SECS")]
    crash_after: Option<u64>,
    /// Sleep this long, then exit cleanly with --exit-code (default 0)
    #[arg(long, value_name = "SECS")]
    exit_after: Option<u64>,
    /// Exit code for --crash-after / --exit-after (defaults: 1 / 0)
    #[arg(long, value_name = "CODE")]
    exit_code: Option<i32>,
    /// Panic! immediately — the worst-case death path
    #[arg(long)]
    panic: bool,
    /// Read stdin to EOF (blocks on the daemon's PTY)
    #[arg(long)]
    read_stdin: bool,
    /// Report SIGTERM receipts but ignore them — only SIGKILL completes the kill
    #[arg(long)]
    ignore_term: bool,
    /// Report SIGINT but ignore it to exercise the stop timeout
    #[arg(long)]
    ignore_int: bool,
    /// Print the full environment at start as sorted KEY=VALUE lines
    #[arg(long)]
    print_env: bool,
    /// Print the working directory at start as `cwd <path>` — the
    /// spawn's chdir proof
    #[arg(long)]
    print_cwd: bool,
    /// Print the tty's winsize once at start — `winsize RxC` (the
    /// born-at-the-geometry proof; the SIGWINCH receipt covers only
    /// changes after this)
    #[arg(long)]
    winsize_at_boot: bool,
    /// Serve an HTTP health endpoint on this localhost port — GET on
    /// the route answers `200 OK`, any other path answers `404` (the
    /// wrong-route failure path)
    #[arg(long, value_name = "PORT")]
    http_healthcheck_port: Option<u16>,
    /// The HTTP health endpoint's path (default `/healthz`)
    #[arg(long, value_name = "ROUTE", requires = "http_healthcheck_port")]
    http_healthcheck_route: Option<String>,
    /// Sleep this many milliseconds before answering each HTTP
    /// health request — a slow endpoint for the probe's per-request
    /// timeout
    #[arg(long, value_name = "MS", requires = "http_healthcheck_port")]
    http_healthcheck_latency: Option<u64>,
    /// The HTTP route answers `404` until this file exists, then
    /// `200` — the 404-until-flip double: create the file and the
    /// endpoint is ready (the readiness transition, testable)
    #[arg(long, value_name = "FILE", requires = "http_healthcheck_port")]
    http_healthcheck_flip: Option<std::path::PathBuf>,
    /// While this file exists, each HTTP health request sleeps
    /// `--http-healthcheck-slow-ms` before answering (a DELIBERATELY
    /// STALLED responder that turns slow mid-life — the continuous
    /// watch's per-probe timeout bites while the same endpoint
    /// latched fast at boot); absent, the requests ride
    /// `--http-healthcheck-latency`. The file re-stats per
    /// connection, like the readiness flip
    #[arg(
        long,
        value_name = "FILE",
        requires = "http_healthcheck_port",
        requires = "http_healthcheck_slow_ms"
    )]
    http_healthcheck_slow_flip: Option<std::path::PathBuf>,
    /// The stall's length — the pair with
    /// `--http-healthcheck-slow-flip`
    #[arg(
        long,
        value_name = "MS",
        requires = "http_healthcheck_port",
        requires = "http_healthcheck_slow_flip"
    )]
    http_healthcheck_slow_ms: Option<u64>,
    /// Every `MS`, a blackout window of
    /// `--http-healthcheck-blackout-for MS` in which the endpoint
    /// answers `503` on EVERY path — still accepting (the phase is
    /// computed per request against the service's start; the FIRST
    /// cycle is a birth grace — the endpoint serves it, the first
    /// window opens at `every`): the http flap-maker for the
    /// continuous checks
    #[arg(
        long,
        value_name = "MS",
        requires = "http_healthcheck_port",
        requires = "http_healthcheck_blackout_for",
        value_parser = clap::value_parser!(u64).range(1..)
    )]
    http_healthcheck_blackout_every: Option<u64>,
    /// The http blackout window's length: `for >= every` is a
    /// permanent blackout, `for = 0` never blackouts
    #[arg(
        long,
        value_name = "MS",
        requires = "http_healthcheck_port",
        requires = "http_healthcheck_blackout_every"
    )]
    http_healthcheck_blackout_for: Option<u64>,
    /// Bind this localhost TCP port and answer `ping` payloads with
    /// `pong` — a served port, not merely a bound one
    #[arg(long, value_name = "PORT")]
    tcp_bind_port: Option<u16>,
    /// Sleep this many milliseconds before binding the TCP port —
    /// connect refused, then listening
    #[arg(long, value_name = "MS", requires = "tcp_bind_port")]
    tcp_bind_delay: Option<u64>,
    /// Every `MS`, a blackout window of
    /// `--tcp-bind-blackout-for MS` in which the LISTENER GOES DOWN —
    /// connects refuse (the only flap a connect probe can see) — and
    /// it rebinds at the window's end. The FIRST cycle is a birth
    /// grace: the listener serves it, the first window opens at
    /// `every`
    #[arg(
        long,
        value_name = "MS",
        requires = "tcp_bind_port",
        requires = "tcp_bind_blackout_for",
        value_parser = clap::value_parser!(u64).range(1..)
    )]
    tcp_bind_blackout_every: Option<u64>,
    /// The tcp blackout window's length: `for >= every` is a
    /// permanent blackout, `for = 0` never blackouts
    #[arg(
        long,
        value_name = "MS",
        requires = "tcp_bind_port",
        requires = "tcp_bind_blackout_every"
    )]
    tcp_bind_blackout_for: Option<u64>,
    /// Bind this Unix socket path and answer `ping` payloads with
    /// `pong` — the socket file outlives the spirit's death (the
    /// exists-but-deaf trap)
    #[arg(long, value_name = "PATH")]
    uds_bind_socket: Option<std::path::PathBuf>,
    /// Sleep this many milliseconds before binding the Unix socket —
    /// the path stays absent until the bind lands
    #[arg(long, value_name = "MS", requires = "uds_bind_socket")]
    uds_bind_delay: Option<u64>,
    /// Every `MS`, a blackout window of
    /// `--uds-bind-blackout-for MS` in which the LISTENER GOES DOWN —
    /// connects refuse; the socket file STAYS through the window (the
    /// mid-flap exists-but-deaf trap) and the rebind at the window's
    /// end clears the stale path before it binds. The FIRST cycle is
    /// a birth grace: the listener serves it, the first window opens
    /// at `every`
    #[arg(
        long,
        value_name = "MS",
        requires = "uds_bind_socket",
        requires = "uds_bind_blackout_for",
        value_parser = clap::value_parser!(u64).range(1..)
    )]
    uds_bind_blackout_every: Option<u64>,
    /// The uds blackout window's length: `for >= every` is a
    /// permanent blackout, `for = 0` never blackouts
    #[arg(
        long,
        value_name = "MS",
        requires = "uds_bind_socket",
        requires = "uds_bind_blackout_every"
    )]
    uds_bind_blackout_for: Option<u64>,
}

fn main() {
    let args = Args::parse();

    // Worst-case death path, immediately — nothing else gets set up.
    if args.panic {
        panic!("👻 poltergeist was asked to panic");
    }

    if args.print_env {
        for line in sorted_env_lines(std::env::vars().collect()) {
            println!("{line}");
        }
        let _ = io::stdout().flush();
    }

    // The cwd receipt at boot: where the daemon actually seated the
    // spawn — the expansion + anchor proof (a `$VAR`-bearing `cwd`
    // lands HERE resolved, or the attempt never lived).
    if args.print_cwd {
        match std::env::current_dir() {
            Ok(dir) => println!("cwd {}", dir.display()),
            Err(err) => println!("cwd unavailable: {err}"),
        }
        let _ = io::stdout().flush();
    }

    // The winsize receipt at boot: what the tty says NOW — the
    // proof a summon was BORN at the seat's geometry (the SIGWINCH
    // receipt only covers changes after registration).
    if args.winsize_at_boot {
        match winsize_on(libc::STDOUT_FILENO) {
            Some((rows, cols)) => println!("winsize {rows}x{cols}"),
            None => println!("winsize unavailable"),
        }
        let _ = io::stdout().flush();
    }

    if args.read_stdin {
        // stdin is the pty slave (the daemon never wires /dev/null —
        // portable-pty has no stdin override). In the no-feed fixture
        // the read blocks until Ctrl-C interrupts the child.
        let mut buf = Vec::new();
        let outcome = io::stdin().lock().read_to_end(&mut buf);
        println!(
            "stdin: {} ({} bytes)",
            if outcome.is_ok() { "EOF" } else { "error" },
            buf.len()
        );
        let _ = io::stdout().flush();
    }

    let exit_code = resolve_exit_code(args.exit_code, args.crash_after.is_some());
    if let Some(secs) = args.crash_after {
        die_after(secs, exit_code);
    }
    if let Some(secs) = args.exit_after {
        die_after(secs, exit_code);
    }

    if let Some(text) = args.stdout_text {
        spawn_streamer(
            text,
            args.stdout_every,
            args.stdout_count,
            args.color,
            false,
        );
    }
    if let Some(text) = args.stderr_text {
        spawn_streamer(text, args.stderr_every, args.stderr_count, args.color, true);
    }
    if let Some(path) = args.disk_write_file {
        spawn_disk_writer(path, args.disk_write_every, args.disk_write_bytes);
    }

    // The health-check services, silent at boot — a bound port IS the
    // signal. Detached accept threads: the main thread stays with the
    // signal loop, and a later kill (or a timer death) takes the
    // whole spirit down, sockets and all.
    if let Some(port) = args.http_healthcheck_port {
        let route = args
            .http_healthcheck_route
            .unwrap_or_else(|| "/healthz".to_string());
        serve_http_health(
            port,
            route,
            args.http_healthcheck_latency.unwrap_or(0),
            args.http_healthcheck_flip,
            args.http_healthcheck_slow_flip
                .zip(args.http_healthcheck_slow_ms),
            args.http_healthcheck_blackout_every
                .zip(args.http_healthcheck_blackout_for),
        );
    }
    if let Some(port) = args.tcp_bind_port {
        serve_tcp_ping(
            port,
            args.tcp_bind_delay.unwrap_or(0),
            args.tcp_bind_blackout_every.zip(args.tcp_bind_blackout_for),
        );
    }
    if let Some(path) = args.uds_bind_socket {
        serve_uds_ping(
            path,
            args.uds_bind_delay.unwrap_or(0),
            args.uds_bind_blackout_every.zip(args.uds_bind_blackout_for),
        );
    }

    // Signal receipts, always on: the iterator pattern keeps the handler to a
    // bare write and all printing + reacting on the main loop — no
    // async-signal-safety hazards.
    let mut signals = Signals::new([SIGHUP, SIGINT, SIGTERM, SIGWINCH])
        .unwrap_or_else(|err| panic!("poltergeist could not summon its signal senses: {err}"));
    for sig in signals.forever() {
        println!("received {} ({})", signal_name(sig), sig);
        let _ = io::stdout().flush();
        match sig {
            SIGWINCH => {
                match winsize_on(libc::STDOUT_FILENO) {
                    Some((rows, cols)) => println!("winsize {rows}x{cols}"),
                    None => println!("winsize unavailable"),
                }
                let _ = io::stdout().flush();
            }
            // Reported above; the reaction itself is skipped — only SIGKILL
            // completes the kill, making the Ctrl-C → grace → SIGKILL ladder
            // visible end-to-end.
            SIGTERM if args.ignore_term => {}
            SIGINT if args.ignore_int => {}
            // Fatal: die from the signal itself, the way an un-handling
            // process would, keeping the supervisor's forensic trail
            // authentic (Signaled, not Exited).
            _ => {
                let _ = signal_hook::low_level::emulate_default_handler(sig);
                // Only reachable if the emulation failed to kill us (e.g.
                // the signal was blocked); fall back to the shell's death
                // convention.
                process::exit(128 + sig);
            }
        }
    }
}

/// `--exit-code` defaults contextually: 1 for `--crash-after`, 0 for
/// `--exit-after`; explicit always wins.
fn resolve_exit_code(explicit: Option<i32>, crashing: bool) -> i32 {
    explicit.unwrap_or(if crashing { 1 } else { 0 })
}

/// A timer on a detached thread calling `process::exit` — works even
/// while the main thread sits in the signal loop.
fn die_after(secs: u64, code: i32) {
    thread::spawn(move || {
        thread::sleep(Duration::from_secs(secs));
        process::exit(code);
    });
}

/// Stream `count` copies of the (already colored) line to the chosen stream,
/// one every `every` milliseconds — the first included, so line N always
/// lands at N × `every` and a test can compute its arrival; `count == 0`
/// streams forever. `println!`/`eprintln!` lock per call, so receipts on the
/// main thread never wait on a streamer's sleep.
fn spawn_streamer(text: String, every_ms: u64, count: u64, color: bool, to_stderr: bool) {
    let line = stream_line(&text, color.then_some(if to_stderr { "35" } else { "36" }));
    thread::spawn(move || {
        let mut emitted = 0;
        loop {
            thread::sleep(Duration::from_millis(every_ms));
            if to_stderr {
                eprintln!("{line}");
            } else {
                println!("{line}");
            }
            emitted += 1;
            if count != 0 && emitted >= count {
                break;
            }
        }
    });
}

/// One streamed line: wrapped in the given SGR code when `--color` is on
/// (stdout cyan, stderr magenta), verbatim otherwise.
fn stream_line(text: &str, sgr: Option<&str>) -> String {
    match sgr {
        Some(code) => format!("\x1b[{code}m{text}\x1b[0m"),
        None => text.to_string(),
    }
}

/// Append `bytes` to `path` every `every_ms` milliseconds — the first
/// write included, so byte N lands at N × `every_ms` like the
/// streamers' lines. Each write is followed by `sync_data`: the
/// bytes reach the disk whatever the platform's IO accounting counts
/// (syscall-level or physical), so the stats sampler's accumulated
/// proof is deterministic. A write that fails (the fixture dir gone)
/// ends the loop silently — a test spirit, not a logger.
fn spawn_disk_writer(path: std::path::PathBuf, every_ms: u64, bytes: u64) {
    thread::spawn(move || {
        let chunk = vec![b'x'; bytes.max(1) as usize];
        loop {
            thread::sleep(Duration::from_millis(every_ms));
            let Ok(mut file) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&path)
            else {
                break;
            };
            if file.write_all(&chunk).is_err() || file.sync_data().is_err() {
                break;
            }
        }
    });
}

/// How long one health connection may take to speak before the spirit
/// stops listening to it — tests are local; a stalled client must not
/// hold its thread forever.
const HEALTH_READ_TIMEOUT: Duration = Duration::from_secs(2);

/// Cap on the HTTP request head the responder will buffer before it
/// stops reading (a test spirit, not a web server).
const HEALTH_HEAD_CAP: usize = 8 * 1024;

/// THE WINDOW LAW: the service is blacked out iff its PHASE sits
/// inside the window — `phase % every < for` — where the phase is
/// the elapsed time MINUS one full cycle. THE BIRTH GRACE: the
/// clock starts one cycle in, so the spirit is BORN SERVING and its
/// first window opens at `every`, not at boot — a continuous
/// check's first probe (which fires immediately) meets a healthy
/// endpoint and latches, instead of eating a window that started
/// before it existed. `for >= every` is a permanent blackout (from
/// the first window onward); `for = 0` never blackouts (no phase
/// is below zero). The phase is computed against the SERVICE's
/// start, statelessly: each ask re-derives the answer, no timer
/// owns the transition. Pure in (elapsed, every, for) so the law is
/// testable; the services just feed it.
fn blacked_out(elapsed_ms: u64, every_ms: u64, for_ms: u64) -> bool {
    elapsed_ms
        .checked_sub(every_ms)
        .is_some_and(|phase| phase % every_ms < for_ms)
}

/// The HTTP health endpoint: GET on the route answers `200 OK` when
/// the endpoint is healthy, anything else `404 Not Found` — the
/// wrong-route failure path E2Es exploit, and the flip file's
/// 404-until-flip double rides the same law (healthy is the route
/// match AND the flip's absence-or-existence). During a blackout
/// window EVERY path answers `503 Service Unavailable` — the
/// endpoint still accepts, the window outranks the route and the
/// flip alike. Pure in (route, request target, healthy, blacked
/// out) so the law is testable; the accept loop just feeds it.
fn http_response_for(route: &str, target: &str, healthy: bool, blacked_out: bool) -> &'static str {
    if blacked_out {
        return "HTTP/1.1 503 Service Unavailable\r\nContent-Type: text/plain\r\nContent-Length: 8\r\nConnection: close\r\n\r\nblackout";
    }
    let path = target.split('?').next().unwrap_or(target);
    if healthy && path == route {
        "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 2\r\nConnection: close\r\n\r\nOK"
    } else {
        "HTTP/1.1 404 Not Found\r\nContent-Type: text/plain\r\nContent-Length: 4\r\nConnection: close\r\n\r\nnope"
    }
}

/// The reply for a received health payload: `pong` when the payload
/// says `ping` anywhere in it, none otherwise (the connection just
/// closes — a bare connect without a protocol still proves the port
/// is served, which is all a connect-probe needs).
fn ping_reply(payload: &[u8]) -> Option<&'static str> {
    payload
        .windows(4)
        .any(|window| window == b"ping")
        .then_some("pong")
}

/// One accepted ping connection: read one payload, answer `pong`
/// when it says `ping` (the connection just closes otherwise — a
/// bare connect without a protocol still proves the port is
/// served). The caller sets the read timeout (TcpStream and
/// UnixStream spell it on their concrete types; this is theirs).
fn handle_ping_conn(mut stream: impl std::io::Read + std::io::Write) {
    let mut buf = [0u8; 64];
    let spoken = match stream.read(&mut buf) {
        Ok(n) => ping_reply(&buf[..n]).is_some(),
        Err(_) => false,
    };
    if spoken {
        let _ = stream.write_all(b"pong");
        let _ = stream.flush();
    }
}

/// One accepted connection's HTTP exchange: read the request head
/// (bounded, timed), then — after the response latency — match the
/// route, answer, close. The sleep sits BETWEEN the read and the
/// write: a slow ENDPOINT (the probe's per-request timeout bites on
/// the wait), not a deaf one.
fn serve_http_conn(
    mut stream: std::net::TcpStream,
    route: &str,
    latency_ms: u64,
    flip: Option<&std::path::Path>,
    slow_flip: Option<&std::path::Path>,
    slow_ms: u64,
    blacked_out: bool,
) {
    let _ = stream.set_read_timeout(Some(HEALTH_READ_TIMEOUT));
    let mut carry = Vec::new();
    let mut buf = [0u8; 512];
    loop {
        if carry.len() > HEALTH_HEAD_CAP || carry.windows(4).any(|w| w == b"\r\n\r\n") {
            break;
        }
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => carry.extend_from_slice(&buf[..n]),
        }
    }
    // The request line is everything before the first CRLF: METHOD SP
    // TARGET SP VERSION. Malformed heads get silence (just the close).
    let line = carry.split(|b| *b == b'\r').next().unwrap_or(&[]);
    let target = line
        .split(|b| *b == b' ')
        .nth(1)
        .map(|bytes| String::from_utf8_lossy(bytes).into_owned());
    if let Some(target) = target {
        // The answer's delay: the stall flip re-stats per connection
        // — while its file exists the response THINKS `slow_ms`
        // (a deliberately stalled responder that turned slow
        // mid-life), otherwise it rides the base latency.
        let delay = if slow_flip.is_some_and(std::path::Path::exists) {
            slow_ms
        } else {
            latency_ms
        };
        thread::sleep(Duration::from_millis(delay));
        // The flip re-stats per connection: the readiness the probe
        // sees is the readiness AT the ask, not at the spirit's boot.
        let healthy = flip.is_none_or(std::path::Path::exists);
        let _ =
            stream.write_all(http_response_for(route, &target, healthy, blacked_out).as_bytes());
        let _ = stream.flush();
    }
}

/// The `--http-healthcheck-port` service: a localhost listener whose
/// every connection is answered by [`serve_http_conn`] on a detached
/// thread (one stalled client never blocks the accept loop). The
/// flip path, when given, gates the route's readiness: the route
/// answers `404` while the file is absent, `200` once it exists —
/// each connection re-stats the file, so the flip is observed at
/// the probe that follows it. The blackout pair, when given, keeps
/// the listener UP but speaks `503` through its window: the phase
/// is computed per CONNECTION against the service's start —
/// stateless, no timer, the answer re-derived at every ask.
fn serve_http_health(
    port: u16,
    route: String,
    latency_ms: u64,
    flip: Option<std::path::PathBuf>,
    slow: Option<(std::path::PathBuf, u64)>,
    blackout: Option<(u64, u64)>,
) {
    thread::spawn(move || {
        let start = Instant::now();
        let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, port))
            .unwrap_or_else(|err| panic!("poltergeist http health bind {port}: {err}"));
        for stream in listener.incoming().flatten() {
            let blacked_out = blackout.is_some_and(|(every_ms, for_ms)| {
                blacked_out(start.elapsed().as_millis() as u64, every_ms, for_ms)
            });
            let route = route.clone();
            let flip = flip.clone();
            let slow = slow.clone();
            thread::spawn(move || {
                let (slow_flip, slow_ms) = match &slow {
                    Some((path, ms)) => (Some(path.as_path()), *ms),
                    None => (None, 0),
                };
                serve_http_conn(
                    stream,
                    &route,
                    latency_ms,
                    flip.as_deref(),
                    slow_flip,
                    slow_ms,
                    blacked_out,
                );
            });
        }
    });
}

/// The `--tcp-bind-port` service: a localhost listener that reads one
/// payload per connection and answers `pong` when it hears `ping`.
/// The bind delay comes first — the port refuses connects until it
/// lands (the refused-then-listening transition). With the blackout
/// pair, the accept loop runs WINDOW-AWARE: during a blackout window
/// the LISTENER GOES DOWN (drop it — connects refuse, the only flap
/// a connect probe can see), and at the window's end it rebinds. No
/// exact phase math: the down state is entered when the law says so
/// and polled until it doesn't (a 10ms wake — the daemon's 250ms
/// probe interval reads the rhythm, not the boundary). No blackout:
/// the plain blocking accept, byte-for-byte yesterday's loop.
fn serve_tcp_ping(port: u16, bind_delay_ms: u64, blackout: Option<(u64, u64)>) {
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(bind_delay_ms));
        let start = Instant::now();
        let bind = || std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, port));
        let mut listener =
            bind().unwrap_or_else(|err| panic!("poltergeist tcp bind {port}: {err}"));
        let Some((every_ms, for_ms)) = blackout else {
            for stream in listener.incoming().flatten() {
                thread::spawn(move || {
                    let _ = stream.set_read_timeout(Some(HEALTH_READ_TIMEOUT));
                    handle_ping_conn(stream);
                });
            }
            return;
        };
        listener
            .set_nonblocking(true)
            .expect("poltergeist tcp nonblocking");
        loop {
            if blacked_out(start.elapsed().as_millis() as u64, every_ms, for_ms) {
                // THE LISTENER GOES DOWN for the window — connects
                // refuse until the rebind.
                drop(listener);
                loop {
                    thread::sleep(Duration::from_millis(10));
                    let now = start.elapsed().as_millis() as u64;
                    if !blacked_out(now, every_ms, for_ms) {
                        break;
                    }
                }
                listener =
                    bind().unwrap_or_else(|err| panic!("poltergeist tcp rebind {port}: {err}"));
                listener
                    .set_nonblocking(true)
                    .expect("poltergeist tcp nonblocking");
                continue;
            }
            match listener.accept() {
                Ok((stream, _)) => {
                    thread::spawn(move || {
                        let _ = stream.set_read_timeout(Some(HEALTH_READ_TIMEOUT));
                        handle_ping_conn(stream);
                    });
                }
                Err(_) => thread::sleep(Duration::from_millis(20)),
            }
        }
    });
}

/// The `--uds-bind-socket` service: a unix listener with the same
/// ping law, behind the same kind of bind delay. The stale socket
/// file from a previous life is cleared AT THE BIND (after the
/// delay) — an early-killed spirit must never unlink a live
/// predecessor's socket path. After the spirit's death the file
/// STAYS — the exists-but-deaf trap (path present, nothing
/// listening) is a feature the UDS probe's tests lean on. With the
/// blackout pair, the same window-aware loop as the tcp listener —
/// and the trap rides the flap: the socket file STAYS in place
/// through the window (a mid-flap exists-but-deaf path: a stat
/// would see it, the refused connect is the truth), and the rebind
/// clears the stale path before it binds.
fn serve_uds_ping(path: std::path::PathBuf, bind_delay_ms: u64, blackout: Option<(u64, u64)>) {
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(bind_delay_ms));
        let start = Instant::now();
        let bind = || {
            let _ = std::fs::remove_file(&path);
            std::os::unix::net::UnixListener::bind(&path)
        };
        let mut listener =
            bind().unwrap_or_else(|err| panic!("poltergeist uds bind {}: {err}", path.display()));
        let Some((every_ms, for_ms)) = blackout else {
            for stream in listener.incoming().flatten() {
                thread::spawn(move || {
                    let _ = stream.set_read_timeout(Some(HEALTH_READ_TIMEOUT));
                    handle_ping_conn(stream);
                });
            }
            return;
        };
        listener
            .set_nonblocking(true)
            .expect("poltergeist uds nonblocking");
        loop {
            if blacked_out(start.elapsed().as_millis() as u64, every_ms, for_ms) {
                // THE LISTENER GOES DOWN for the window — the file
                // STAYS (the mid-flap deaf trap), connects refuse.
                drop(listener);
                loop {
                    thread::sleep(Duration::from_millis(10));
                    let now = start.elapsed().as_millis() as u64;
                    if !blacked_out(now, every_ms, for_ms) {
                        break;
                    }
                }
                listener = bind().unwrap_or_else(|err| {
                    panic!("poltergeist uds rebind {}: {err}", path.display())
                });
                listener
                    .set_nonblocking(true)
                    .expect("poltergeist uds nonblocking");
                continue;
            }
            match listener.accept() {
                Ok((stream, _)) => {
                    thread::spawn(move || {
                        let _ = stream.set_read_timeout(Some(HEALTH_READ_TIMEOUT));
                        handle_ping_conn(stream);
                    });
                }
                Err(_) => thread::sleep(Duration::from_millis(20)),
            }
        }
    });
}

/// The `--print-env` payload: `KEY=VALUE` lines sorted by key, for
/// deterministic test assertions. Pure — the process env is collected at the
/// edge (`main`).
fn sorted_env_lines(mut vars: Vec<(String, String)>) -> Vec<String> {
    vars.sort_by(|a, b| a.0.cmp(&b.0));
    vars.into_iter()
        .map(|(key, value)| format!("{key}={value}"))
        .collect()
}

/// Name for the numbers the signal iterator yields (receipt line is
/// `received <SIG> (<n>)`); unknown numbers stay honest.
fn signal_name(sig: i32) -> &'static str {
    match sig {
        SIGHUP => "SIGHUP",
        SIGINT => "SIGINT",
        SIGTERM => "SIGTERM",
        SIGWINCH => "SIGWINCH",
        _ => "unknown",
    }
}

#[cfg(test)]
mod tests {
    use super::blacked_out;
    use super::http_response_for;
    use super::ping_reply;
    use super::resolve_exit_code;
    use super::signal_name;
    use super::sorted_env_lines;
    use super::stream_line;
    use signal_hook::consts::SIGHUP;
    use signal_hook::consts::SIGINT;
    use signal_hook::consts::SIGTERM;
    use signal_hook::consts::SIGWINCH;

    #[test]
    fn the_http_route_answers_ok_and_anywhere_else_does_not() {
        let ok = http_response_for("/healthz", "/healthz", true, false);
        assert!(ok.starts_with("HTTP/1.1 200 OK\r\n"));
        assert!(ok.ends_with("\r\n\r\nOK"));

        let missed = http_response_for("/healthz", "/wrong", true, false);
        assert!(missed.starts_with("HTTP/1.1 404 Not Found\r\n"));

        // A query string is not part of the path: the route answers
        // with it attached.
        assert!(
            http_response_for("/healthz", "/healthz?probe=1", true, false)
                .starts_with("HTTP/1.1 200 OK\r\n")
        );

        // The flip gate: an UNHEALTHY endpoint answers 404 even on
        // the route — the 404-until-flip double's whole law (the
        // flip file absent is pending, present is ready).
        assert!(
            http_response_for("/healthz", "/healthz", false, false)
                .starts_with("HTTP/1.1 404 Not Found\r\n")
        );
        assert!(
            http_response_for("/healthz", "/wrong", false, false)
                .starts_with("HTTP/1.1 404 Not Found\r\n")
        );
    }

    #[test]
    fn the_blackout_window_answers_503_on_every_path() {
        // In the window the endpoint still ACCEPTS but the answer is
        // `503` — on the route, off it, healthy or not: the window
        // outranks the route and the flip alike (the phase is
        // computed per request; the responder just speaks it).
        for (route, target, healthy) in [
            ("/healthz", "/healthz", true),
            ("/healthz", "/wrong", true),
            ("/healthz", "/healthz", false),
        ] {
            let answer = http_response_for(route, target, healthy, true);
            assert!(
                answer.starts_with("HTTP/1.1 503 Service Unavailable\r\n"),
                "{answer}"
            );
            assert!(answer.ends_with("\r\n\r\nblackout"), "{answer}");
        }
    }

    #[test]
    fn the_window_law_blacks_out_only_its_phase() {
        // The phase clock starts ONE CYCLE IN: the first `every` ms
        // are the birth grace (the spirit is born serving — a
        // continuous check's first probe latches), and the windows
        // are [every·k, every·k + for) for k >= 1 — the boundary
        // itself is OUT (for = 300: elapsed 1300 is alive).
        let (every, for_ms) = (1000, 300);
        for born_serving in [0, 1, 299, 500, 999] {
            assert!(
                !blacked_out(born_serving, every, for_ms),
                "elapsed {born_serving}: the birth grace serves"
            );
        }
        for inside in [1000, 1001, 1299] {
            assert!(
                blacked_out(inside, every, for_ms),
                "elapsed {inside}: cycle 1's window"
            );
        }
        for outside in [1300, 1500, 1999] {
            assert!(
                !blacked_out(outside, every, for_ms),
                "elapsed {outside}: out of the window"
            );
        }
        // The next cycle re-enters: the rhythm is PERIODIC.
        assert!(blacked_out(2000, every, for_ms), "cycle 2, phase 0");
        assert!(blacked_out(2299, every, for_ms), "cycle 2, phase 299");
        assert!(!blacked_out(2300, every, for_ms), "cycle 2, phase 300");
    }

    #[test]
    fn the_zero_window_never_blacks_out_and_the_full_window_never_lives() {
        // for = 0: no phase is below zero — never blacked out (the
        // legal no-op the flag pairing allows), birth grace or not.
        for elapsed in [0, 1, 999, 1000, 1500] {
            assert!(!blacked_out(elapsed, 1000, 0), "for = 0 never blackouts");
        }
        // for >= every: every phase is below it — the PERMANENT
        // blackout from the first window onward (the birth grace
        // still serves the first cycle).
        for elapsed in [0, 500, 999] {
            assert!(
                !blacked_out(elapsed, 1000, 1000),
                "elapsed {elapsed}: the birth grace serves even a permanent blackout"
            );
        }
        for elapsed in [1000, 1500, 2500] {
            assert!(blacked_out(elapsed, 1000, 1000), "for = every is permanent");
            assert!(blacked_out(elapsed, 1000, 5000), "for > every is permanent");
        }
    }

    #[test]
    fn ping_payloads_get_pong_and_otherwise_silence() {
        assert_eq!(ping_reply(b"ping"), Some("pong"));
        assert_eq!(ping_reply(b"PING pong ping"), Some("pong"));
        assert_eq!(ping_reply(b"pong"), None);
        assert_eq!(ping_reply(b""), None);
        // Shorter than the needle: the window scan stays empty, not a
        // panic.
        assert_eq!(ping_reply(b"pin"), None);
    }

    #[test]
    fn exit_code_defaults_contextually() {
        assert_eq!(resolve_exit_code(None, true), 1); // --crash-after
        assert_eq!(resolve_exit_code(None, false), 0); // --exit-after
        assert_eq!(resolve_exit_code(Some(7), true), 7);
        assert_eq!(resolve_exit_code(Some(7), false), 7);
    }

    #[test]
    fn color_wraps_the_line_in_sgr_codes() {
        assert_eq!(stream_line("hi", Some("36")), "\x1b[36mhi\x1b[0m");
        assert_eq!(stream_line("hi", Some("35")), "\x1b[35mhi\x1b[0m");
        assert_eq!(stream_line("hi", None), "hi");
    }

    #[test]
    fn env_lines_come_out_sorted_by_key() {
        let lines = sorted_env_lines(vec![
            ("ZULU".to_string(), "1".to_string()),
            ("ALPHA".to_string(), "a=b".to_string()),
            ("MIKE".to_string(), String::new()),
        ]);
        assert_eq!(lines, vec!["ALPHA=a=b", "MIKE=", "ZULU=1"]);
    }

    #[test]
    fn env_lines_of_an_empty_environment_are_empty() {
        assert!(sorted_env_lines(Vec::new()).is_empty());
    }

    #[test]
    fn signal_names_map_from_the_numbers_the_iterator_yields() {
        assert_eq!(signal_name(SIGHUP), "SIGHUP");
        assert_eq!(signal_name(SIGINT), "SIGINT");
        assert_eq!(signal_name(SIGTERM), "SIGTERM");
        assert_eq!(signal_name(SIGWINCH), "SIGWINCH");
        assert_eq!(signal_name(9999), "unknown");
    }
}
