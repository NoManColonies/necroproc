use std::collections::HashMap;
use std::num::NonZeroU16;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use parking_lot::Mutex;
use parking_lot::RwLock;
use tokio::io::AsyncReadExt;
use tokio::io::AsyncWriteExt;
use tokio::net::UnixStream;
use tokio::sync::broadcast;
use tokio::sync::watch;

use super::Operations;
use super::ResizeSeat;
use super::sse::subscribe_and_snapshot;
use crate::entity::EnvLayers;
use crate::entity::OutputChunk;
use crate::entity::PresetName;
use crate::entity::ProcessInstruction;
use crate::entity::ProcessMetadata;
use crate::entity::ProcessName;
use crate::entity::State;
use crate::screen::terminals::Terminals;
use crate::screen::window::Window;
use crate::supervisor::Grimoire;
use crate::wire::LifecycleEvent;
use crate::wire::ProcessesSnapshot;
use crate::wire::ScreenGeometry;
use crate::wire::sse;

mod approval;
mod lifecycle;
mod operations;
mod resize;
mod secrets;
mod stream;
mod streams;

/// One-process grimoire, built directly (the prod path is
/// `from_resolved`, covered in the grimoire tests) so tests can reach
/// into the metadata and drive it like a pump would.
fn shared() -> (Arc<Grimoire>, Arc<ProcessMetadata>) {
    let mut presets = HashMap::new();
    presets.insert(PresetName::new("default"), instruction("api", "default"));
    let meta = Arc::new(ProcessMetadata::new(
        &ProcessName::new("api"),
        presets,
        PresetName::new("default"),
        PresetName::new("default"),
        false,
        NonZeroU16::new(24).unwrap(),
        NonZeroU16::new(80).unwrap(),
        crate::config::DEFAULT_SCROLLBACK_CAPACITY,
    ));
    let mut metadata = HashMap::new();
    metadata.insert(ProcessName::new("api"), meta.clone());
    // A second catalog entry sharing the same metadata — the seat
    // tests' second process (per-process seats coexist).
    metadata.insert(ProcessName::new("web"), meta.clone());
    let grimoire = Arc::new(Grimoire {
        tasks: Default::default(),
        metadata: RwLock::new(metadata),
        handles: RwLock::new(HashMap::new()),
        pins: RwLock::new(Vec::new()),
        events: broadcast::channel(1024).0,
        banner_zone: parking_lot::RwLock::new(jiff::tz::TimeZone::UTC).into(),
        boot_geometry: crate::wire::ScreenGeometry {
            rows: 24,
            cols: 80,
            scrollback_capacity: crate::config::DEFAULT_SCROLLBACK_CAPACITY,
        },
        watchdogs: Mutex::new(HashMap::new()),
        progress: Mutex::new(HashMap::new()),
        pending_raises: Mutex::new(HashMap::new()),
        pending_restarts: Mutex::new(HashMap::new()),
        deferred_shields: Mutex::new(Default::default()),
        stats: tokio::sync::watch::channel(crate::wire::StatsFrame::unsampled()).0,
    });
    (grimoire, meta)
}

fn instruction(process: &str, preset: &str) -> ProcessInstruction {
    ProcessInstruction {
        process: ProcessName::new(process),
        preset: PresetName::new(preset),
        implicit_default: true,
        summary: None,
        description: None,
        cmd: "/usr/bin/true".to_string(),
        args: Vec::new(),
        cwd: None,
        config_dir: std::env::temp_dir().canonicalize().expect("temp dir"),
        env: EnvLayers {
            process_env_files: Vec::new(),
            process_env: Default::default(),
            preset_env_files: Vec::new(),
            preset_env: Default::default(),
            process_env_whitelist: None,
            preset_env_whitelist: None,
            process_strip_env_prefixes: Vec::new(),
            preset_strip_env_prefixes: Vec::new(),
        },
        seals: Vec::new(),
        watches: crate::entity::WatchLayers::default(),
        depends_on: Vec::new(),
        deferred: false,
        stop_timeout: crate::entity::DEFAULT_STOP_TIMEOUT,
        conflict_with: Vec::new(),
        clear_on_start: false,
        preserve_scrollback: false,
        snapshot_file: None,
        pre_spawn: Vec::new(),
        postmortem: Vec::new(),
        before_init: Vec::new(),
        post_cleanup: Vec::new(),
        on_restart: Vec::new(),
        on_healthy: Vec::new(),
        secrets: Vec::new(),
        check: None,
    }
}

/// Serve the router on a temp UDS; returns the socket path. The file
/// name carries a global counter — wall-clock suffixes can collide on
/// coarse clocks when tests spawn servers concurrently.
async fn spawn_server(grimoire: Arc<Grimoire>) -> PathBuf {
    spawn_server_farewell(grimoire).await.0
}

/// The same, with the goodbye receiver surfaced — the shutdown
/// endpoint's and the streams' testmate (`true` = going down).
async fn spawn_server_farewell(grimoire: Arc<Grimoire>) -> (PathBuf, watch::Receiver<bool>) {
    static SERVER_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = SERVER_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!(
        "necroproc-server-{}-{seq}.sock",
        std::process::id()
    ));
    // A dead test binary leaves its socket file behind, and pids
    // recycle — a fresh run can inherit a corpse on its own path
    // and read `AddrInUse`. Test sockets are never legitimately
    // live at bind time: the corpse goes.
    let _ = std::fs::remove_file(&path);
    let listener = tokio::net::UnixListener::bind(&path).expect("bind the test socket");
    let (farewell, going_down) = watch::channel(false);
    let ledger = std::sync::Arc::new(crate::config::reload::ConfigLedger::boot(
        std::path::PathBuf::from("/dev/null"),
        crate::config::ResolvedConfig {
            naming: Default::default(),
            workspaces: vec![],
            task_categories: Default::default(),
            task_parameters: Default::default(),
            task_order: Vec::new(),
            tasks: Default::default(),
            server: None,
            categories: Vec::new(),
            processes: Default::default(),
        },
        crate::config::EffectiveServer {
            socket: path.clone(),
            rows: std::num::NonZeroU16::new(24).unwrap(),
            cols: std::num::NonZeroU16::new(80).unwrap(),
            scrollback_capacity: crate::config::DEFAULT_SCROLLBACK_CAPACITY,
        },
        std::path::PathBuf::from("/"),
        (None, None),
    ));
    let state = super::ApiState::new(
        grimoire,
        ledger,
        std::sync::Arc::new(super::Operations::new()),
        farewell,
        going_down.clone(),
        super::Repose::new(),
    );
    tokio::spawn(async move {
        let _ = axum::serve(listener, super::router(state)).await;
    });
    (path, going_down)
}

async fn connect(path: &std::path::Path) -> UnixStream {
    // Poll briefly: axum accepts as soon as the listener exists, but the
    // first connection can race the task's first poll.
    for _ in 0..50 {
        if let Ok(stream) = UnixStream::connect(path).await {
            return stream;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("server never accepted a connection");
}

/// A full GET that closes the connection; returns (status, body).
async fn get(path: &std::path::Path, route: &str) -> (String, String) {
    let mut stream = connect(path).await;
    let request = format!("GET {route} HTTP/1.1\r\nHost: necroproc\r\nConnection: close\r\n\r\n");
    stream
        .write_all(request.as_bytes())
        .await
        .expect("write request");
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).await.expect("read response");
    let text = String::from_utf8_lossy(&raw).into_owned();
    let (head, body) = text
        .split_once("\r\n\r\n")
        .expect("HTTP response has a header/body split");
    (head.to_string(), body.to_string())
}

/// A GET that keeps the connection open (SSE); the stream is returned
/// for frame reads.
async fn get_stream(path: &std::path::Path, route: &str) -> UnixStream {
    let mut stream = connect(path).await;
    let request = format!("GET {route} HTTP/1.1\r\nHost: necroproc\r\n\r\n");
    stream
        .write_all(request.as_bytes())
        .await
        .expect("write request");
    stream
}

/// Consume the HTTP response head (through the header/body blank line).
/// Reading it also guarantees the handler ran — for SSE routes, that
/// means the broadcast subscriber is registered before we send events.
async fn read_http_head(stream: &mut UnixStream) {
    let mut buf = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        let n = tokio::time::timeout(Duration::from_secs(3), stream.read(&mut byte))
            .await
            .expect("head arrives within 3s")
            .expect("stream readable");
        if n == 0 {
            panic!("stream closed before the response head");
        }
        buf.push(byte[0]);
        if buf.ends_with(b"\r\n\r\n") {
            return;
        }
    }
}

/// Read one SSE frame (everything through the next blank line). The
/// response head must be consumed first ([`read_http_head`]). axum
/// writes SSE frames with bare `\n` line endings — only the HTTP head
/// uses `\r\n`.
async fn read_sse_frame(stream: &mut UnixStream) -> String {
    let mut buf = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        let n = tokio::time::timeout(Duration::from_secs(3), stream.read(&mut byte))
            .await
            .expect("frame arrives within 3s")
            .expect("stream readable");
        if n == 0 {
            panic!("stream closed before a frame");
        }
        buf.push(byte[0]);
        if buf.ends_with(b"\n\n") {
            return String::from_utf8_lossy(&buf).into_owned();
        }
    }
}

/// The `data:` payload of a captured SSE frame. The raw stream is
/// HTTP-chunked, so the frame may be preceded by a chunk-size line —
/// search, don't prefix-strip.
fn sse_data(frame: &str) -> &str {
    let start = frame.find("data: ").expect("data line") + "data: ".len();
    let rest = &frame[start..];
    let end = rest.find('\n').expect("data line ends");
    &rest[..end]
}

/// A full POST with a JSON body that closes the connection; returns
/// (status, body).
async fn post(path: &std::path::Path, route: &str, body: &str) -> (String, String) {
    post_accept(path, route, body, "application/json").await
}

async fn post_accept(
    path: &std::path::Path,
    route: &str,
    body: &str,
    accept: &str,
) -> (String, String) {
    let mut stream = connect(path).await;
    let request = format!(
        "POST {route} HTTP/1.1\r\nHost: necroproc\r\nAccept: {accept}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream
        .write_all(request.as_bytes())
        .await
        .expect("write request");
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).await.expect("read response");
    let text = String::from_utf8_lossy(&raw).into_owned();
    let (head, body) = text
        .split_once("\r\n\r\n")
        .expect("HTTP response has a header/body split");
    (head.to_string(), body.to_string())
}

/// Base64 decode for SSE payloads — the same standard-alphabet wire
/// encoding the daemon emits; a tiny local table keeps the test
/// crate-free.
fn decode_base64(encoded: &str) -> Vec<u8> {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::new();
    let mut bits = 0u32;
    let mut acc = 0u32;
    for ch in encoded.bytes() {
        if ch == b'=' {
            break;
        }
        let value = TABLE.iter().position(|t| *t == ch).expect("base64 char") as u32;
        acc = (acc << 6) | value;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    out
}

/// `GET /screen` speaks the layered `[server]` geometry
/// — the wire truth the TUI's client parsers size themselves by.
#[tokio::test]
async fn screen_reports_the_layered_geometry() {
    let (grimoire, _meta) = shared();
    let path = spawn_server(grimoire).await;
    let (head, body) = get(&path, "/screen").await;
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    let geometry: ScreenGeometry = serde_json::from_str(&body).expect("parse the geometry");
    assert_eq!(
        geometry,
        ScreenGeometry {
            rows: 24,
            cols: 80,
            scrollback_capacity: crate::config::DEFAULT_SCROLLBACK_CAPACITY,
        },
        "the geometry is the server's own, verbatim"
    );
}

#[tokio::test]
async fn processes_reports_synced_deferred_for_the_selected_preset() {
    let (grimoire, api) = shared();
    let web = Arc::new(ProcessMetadata::new(
        &ProcessName::new("web"),
        HashMap::new(),
        PresetName::new("fg"),
        PresetName::new("fg"),
        false,
        NonZeroU16::new(24).unwrap(),
        NonZeroU16::new(80).unwrap(),
        crate::config::DEFAULT_SCROLLBACK_CAPACITY,
    ));
    grimoire
        .metadata
        .write()
        .insert(ProcessName::new("web"), web.clone());
    let mut implicit = api.default_pin();
    let mut selected = instruction("web", "bg");
    selected.implicit_default = false;
    let fallback = instruction("web", "fg");
    api.announce_selection(&implicit);
    web.announce_selection(&selected);
    let path = spawn_server(grimoire).await;
    for deferred in [true, false] {
        implicit.deferred = deferred;
        selected.deferred = deferred;
        api.sync_config(
            &[(implicit.preset.clone(), implicit.clone())].into(),
            &implicit.preset,
            &implicit.preset,
            true,
            vec![],
        );
        web.sync_config(
            &[
                (selected.preset.clone(), selected.clone()),
                (fallback.preset.clone(), fallback.clone()),
            ]
            .into(),
            &fallback.preset,
            &fallback.preset,
            false,
            vec![],
        );
        let (_, body) = get(&path, "/processes").await;
        let snapshot: ProcessesSnapshot = serde_json::from_str(&body).unwrap();
        let rows = snapshot.processes;
        assert!(rows[0].presets.is_empty());
        assert_eq!(rows[0].deferred, deferred);
        assert_eq!(rows[1].deferred, deferred);
        assert_eq!(rows[1].presets[0].deferred, deferred);
        assert!(!rows[1].presets[1].deferred);
    }
}

#[tokio::test]
async fn processes_reports_every_configured_process() {
    let (grimoire, _meta) = shared();
    let path = spawn_server(grimoire).await;

    let (head, body) = get(&path, "/processes").await;
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    let snapshot: ProcessesSnapshot =
        serde_json::from_str(&body).expect("the wire shape round-trips");
    let names: Vec<_> = snapshot
        .processes
        .iter()
        .map(|row| row.name.as_str())
        .collect();
    assert_eq!(names, ["api", "web"], "every configured process, sorted");
    let api = &snapshot.processes[0];
    // The lazy law: the catalog births `idle` — nothing runs until
    // a verb claims it. The pre-raise facts: unselected, uncounted,
    // unpinned.
    assert_eq!(api.state, State::Idle, "born idle");
    assert_eq!(api.restarts, 0);
    assert!(!api.pinned, "born unpinned");
    assert_eq!(api.pid, None, "no live attempt yet");
    assert_eq!(api.active_preset, None, "unselected at birth");
    assert_eq!(
        api.presets,
        [crate::wire::PresetSummary {
            name: PresetName::new("default"),
            depends_on: Vec::new(),
            deferred: false,
        }]
    );
    assert_eq!(
        api.geometry,
        ScreenGeometry {
            rows: 24,
            cols: 80,
            scrollback_capacity: crate::config::DEFAULT_SCROLLBACK_CAPACITY,
        },
        "the summary carries the process's own stored geometry (the boot seed)"
    );
}

#[tokio::test]
async fn an_unknown_process_404s_with_the_api_error_shape() {
    let (grimoire, _meta) = shared();
    let path = spawn_server(grimoire).await;

    let (head, body) = get(&path, "/processes/ghost/output").await;
    assert!(head.starts_with("HTTP/1.1 404"), "{head}");
    assert!(body.contains("no such process: ghost"), "{body}");
}

#[tokio::test]
async fn the_output_dump_serves_the_screen_content() {
    let (grimoire, meta) = shared();
    meta.restore_screen(b"dumped bytes\r\n");
    let path = spawn_server(grimoire).await;

    let (head, body) = get(&path, "/processes/api/output").await;
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert!(head.contains("text/plain"), "{head}");
    assert!(body.contains("dumped bytes"), "{body}");
}

/// The default/current-screen law and the history param: the spill
/// world — 30 lines on the 24-row screen, scrollback holding lines
/// 0..6, the viewport the rest — speaks the viewport ALONE by
/// default, and `?history=true` (the `dump --history` wire) prepends
/// the scrollback.
#[tokio::test]
async fn the_output_dump_defaults_to_the_current_screen_and_history_prepends_the_scrollback() {
    let (grimoire, meta) = shared();
    for i in 0..30 {
        meta.restore_screen(format!("wal flush ok {i}\r\n").as_bytes());
    }
    let path = spawn_server(grimoire).await;

    // The default: the current screen — the early rows live only in
    // the daemon's scrollback. (The needles target the numbered lines,
    // not any bare occurrence — `ok 20` never carries `ok 0`.)
    let (head, body) = get(&path, "/processes/api/output").await;
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert!(body.contains("wal flush ok 29"), "{body}");
    assert!(!body.contains("wal flush ok 0"), "{body}");

    // The param: the scrollback prepends — line 0 rides again.
    let (head, full) = get(&path, "/processes/api/output?history=true").await;
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert!(full.contains("wal flush ok 0"), "{full}");
    assert!(full.contains("wal flush ok 29"), "{full}");
}

/// The replay-safety contract, proved the way the stair-step bug broke
/// it: a
/// screen full of history, dumped, fed into a FRESH terminal on the
/// client's seat (129) — the TUI's resume path. The rows must land at
/// column 0: the dump's separators are CRLF (a terminal honors a bare
/// LF as linefeed WITHOUT carriage return, so every row after the
/// first would stair right by its predecessor's width), and the fresh
/// screen must equal the daemon's own. Every LF in the dump is
/// CR-preceded — there are no bare LFs left.
///
/// The cursor contract (the tail --history fix): the restore is
/// RELATIVE (CUU up to the child's row, then CHA), never an
/// absolute CUP — an absolute row counts from the consumer's
/// SCREEN TOP, which only matches an equal-geometry terminal, so a
/// taller terminal saw the cursor jump up into the printed block
/// and live bytes replaced history. Proven three ways: the
/// equal-geometry replay seats the daemon's exact cursor; a
/// TALLER consumer (40 rows — tail's terminal) lands it at the
/// same content position the daemon's scrollback implies; and no
/// escape in the dump addresses a row;col pair at all.
#[tokio::test]
async fn the_dump_replays_into_a_fresh_terminal_row_aligned() {
    let (_grimoire, meta) = shared();
    // Enough lines to fill the viewport and spill into scrollback —
    // a resume's shape, not a fresh spawn's. 30 CRLF lines on a
    // 24-row screen: scrollback holds lines 0..6, the viewport
    // lines 7..29 on rows 0..22, row 23 empty, cursor (23, 0).
    let mut fed = String::new();
    for i in 0..30 {
        fed.push_str(&format!("wal flush ok {i}\r\n"));
    }
    meta.restore_screen(fed.as_bytes());
    let original = meta.screen_text();
    let (cursor_row, cursor_col) = meta.screen_cursor();
    assert_eq!((cursor_row, cursor_col), (23, 0), "the fed shape");
    let dump = meta.screen_dump(true);

    for window in dump.as_bytes().windows(2) {
        if window[1] == b'\n' {
            assert_eq!(
                window[0],
                b'\r',
                "a bare LF survived the dump: {}",
                String::from_utf8_lossy(window)
            );
        }
    }
    // No absolute CUP anywhere: the only escapes a basic capture
    // carries are SGR runs, and the restore contributes CUU (`A`)
    // and CHA (`G`) alone. An `H` here is the tail bug's signature.
    let escapes: Vec<String> = dump
        .match_indices("\x1b[")
        .map(|(start, _)| {
            let rest = &dump[start + 2..];
            let end = rest
                .find(|c: char| c.is_ascii_alphabetic())
                .map(|at| at + 1)
                .unwrap_or(rest.len());
            rest[..end].to_owned()
        })
        .collect();
    assert!(
        escapes.iter().all(|esc| !esc.ends_with('H')),
        "an absolute CUP survived the dump: {escapes:?}"
    );

    // Equal geometry (the TUI): rows AND cursor match the daemon. The
    // text is the window's rows, read under the law the daemon's own
    // reader reads its screen with; the cursor is the window's — the
    // dump's own read (`screen::dump::cursor`).
    let terminals = Terminals::spawn();
    let client = terminals.birth(24, 80, crate::config::DEFAULT_SCROLLBACK_CAPACITY);
    assert!(
        terminals.feed(client, Bytes::copy_from_slice(dump.as_bytes())),
        "the client takes the dump"
    );
    let window = terminals.window(client, None).expect("the client's window");
    assert_eq!(
        window_text(&window),
        original,
        "the replayed screen must equal the daemon's, row-aligned"
    );
    assert_eq!(
        window.cursor(),
        (cursor_row, cursor_col),
        "the replay must seat the daemon's exact cursor"
    );

    // A taller consumer (tail --history's terminal, 40 rows): the
    // capture scrolls nothing, so the daemon's cursor sits at its
    // absolute grid place — scrollback rows (7) + viewport row
    // (23) — and the relative restore must land exactly there. An
    // absolute CUP would have counted 24 from the top: (23, 0).
    let taller = terminals.birth(40, 80, crate::config::DEFAULT_SCROLLBACK_CAPACITY);
    assert!(
        terminals.feed(taller, Bytes::copy_from_slice(dump.as_bytes())),
        "the tall consumer takes the dump"
    );
    let window = terminals
        .window(taller, None)
        .expect("the tall consumer's window");
    assert_eq!(
        window.cursor(),
        (30, 0),
        "the relative restore lands the cursor where the content says, whatever the height"
    );
}

/// A window's visible text: each row in its columns, the blank rows
/// behind the last cluster gone — the law the daemon's reader reads a
/// screen with, over the cells a client frame is handed (no row of
/// this screen wraps).
fn window_text(window: &Window) -> String {
    let mut out = String::new();
    for row in 0..window.rows() {
        let mut line = String::new();
        let mut seated = 0u16;
        for at in 0..window.cols() {
            if let Some(cell) = window.cell(row, at).filter(|cell| cell.has_text()) {
                while seated < at {
                    line.push(' ');
                    seated += 1;
                }
                line.push_str(cell.text());
                seated += if cell.wide() { 2 } else { 1 };
            }
        }
        out.push_str(&line);
        out.push('\n');
    }
    while out.ends_with('\n') {
        out.pop();
    }
    out
}

#[test]
fn describe_of_exposes_deferred_on_implicit_default_and_explicit_presets() {
    let yaml = "
processes:
  - name: sidecar
    cmd: /usr/bin/true
    deferred: true
  - name: worker
    presets:
      - name: bg
        cmd: /usr/bin/true
        deferred: true
      - name: fg
        cmd: /usr/bin/true
";
    let loaded = crate::config::parse_loaded(yaml, std::path::Path::new("/cfg")).expect("parse");
    let resolved =
        crate::config::normalize(loaded, std::path::Path::new("/home/tester")).expect("normalize");
    let described = super::lifecycle::describe_of(&resolved);
    assert!(described.tasks.is_empty());

    let sidecar = described
        .processes
        .iter()
        .find(|p| p.name.as_str() == "sidecar")
        .expect("sidecar present");
    assert!(
        sidecar.deferred,
        "implicit-default deferred surfaces at top level"
    );
    assert!(sidecar.presets.is_empty());

    let worker = described
        .processes
        .iter()
        .find(|p| p.name.as_str() == "worker")
        .expect("worker present");
    assert!(
        !worker.deferred,
        "explicit-preset process speaks deferred per-preset, not at top level"
    );
    let bg = worker
        .presets
        .iter()
        .find(|p| p.name.as_str() == "bg")
        .expect("bg");
    let fg = worker
        .presets
        .iter()
        .find(|p| p.name.as_str() == "fg")
        .expect("fg");
    assert!(bg.deferred);
    assert!(!fg.deferred);
}
