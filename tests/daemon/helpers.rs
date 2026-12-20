//! The suite's shared helpers: raw HTTP over the socket, the wire
//! and SSE readers, the wait gates, the `block_on` bridge.

use necroproc::wire::ScreenGeometry;
use portable_pty::Child;
use portable_pty::CommandBuilder;
use portable_pty::MasterPty;
use portable_pty::PtySize;
use portable_pty::native_pty_system;
use serde_json::Value;
use std::io::ErrorKind;
use std::io::Read;
use std::io::Write;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::Stdio;
use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;
use std::time::Instant;

/// Raw `GET /health` over the UDS — no HTTP client crate (
/// brings reqwest). Returns the full response bytes.
pub(crate) fn get_health(socket: &Path) -> Vec<u8> {
    let mut stream = UnixStream::connect(socket).expect("connect to the daemon socket");
    stream
        .write_all(b"GET /health HTTP/1.1\r\nHost: necroproc\r\nConnection: close\r\n\r\n")
        .expect("write the request");
    let mut response = Vec::new();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("set a read timeout");
    stream
        .read_to_end(&mut response)
        .expect("read the response");
    response
}

/// A full GET that closes the connection; returns (status line, body).
pub(crate) fn get(socket: &Path, route: &str) -> (String, String) {
    let mut stream = UnixStream::connect(socket).expect("connect to the daemon socket");
    stream
        .write_all(
            format!("GET {route} HTTP/1.1\r\nHost: necroproc\r\nConnection: close\r\n\r\n")
                .as_bytes(),
        )
        .expect("write the request");
    let mut raw = Vec::new();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("set a read timeout");
    stream.read_to_end(&mut raw).expect("read the response");
    let text = String::from_utf8_lossy(&raw).into_owned();
    let (head, body) = text
        .split_once("\r\n\r\n")
        .expect("HTTP response has a header/body split");
    (head.to_string(), body.to_string())
}

/// A full POST with a JSON body; returns (status line, body).
pub(crate) fn post_json(socket: &Path, route: &str, body: &str) -> (String, String) {
    post_json_with_timeout(socket, route, body, Duration::from_secs(15))
}

/// The same call with a longer read window — the pin against a gate
/// whose own timeout (30s) bounds the wait; the read must outlast it.
///
/// The read loop is framing-aware: one read syscall over a busy
/// container's scheduler can outlast ANY single timeout, and a
/// `read_to_end` under that deadline returns a PARTIAL response that
/// reads as a full one (the truncation accident the dev container's
/// busier schedule exposed). Each read polls on a small window while
/// the total deadline holds — the response is only ever judged whole
/// (EOF) or refused by name (the deadline, with the bytes counted).
pub(crate) fn post_json_with_timeout(
    socket: &Path,
    route: &str,
    body: &str,
    total: Duration,
) -> (String, String) {
    let mut stream = UnixStream::connect(socket).expect("connect to the daemon socket");
    let request = format!(
        "POST {route} HTTP/1.1\r\nHost: necroproc\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream
        .write_all(request.as_bytes())
        .expect("write the request");
    let start = Instant::now();
    let mut raw = Vec::new();
    let mut buf = [0u8; 8192];
    loop {
        stream
            .set_read_timeout(Some(Duration::from_millis(250)))
            .expect("set a read timeout");
        match stream.read(&mut buf) {
            Ok(0) => break, // EOF — the response is whole
            Ok(n) => raw.extend_from_slice(&buf[..n]),
            Err(e)
                if matches!(
                    e.kind(),
                    ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
                ) =>
            {
                assert!(
                    start.elapsed() < total,
                    "the daemon's reply never finished in {total:?} ({} bytes read so far)",
                    raw.len()
                );
            }
            Err(e) => panic!("read the response: {e}"),
        }
    }
    let text = String::from_utf8_lossy(&raw).into_owned();
    let (head, body) = text
        .split_once("\r\n\r\n")
        .expect("HTTP response has a header/body split");
    (head.to_string(), body.to_string())
}

/// `GET /processes`, parsed — the assertions work on the real shapes.
/// THE LAZY WORLD's verb: pin the named roots and wait for every one
/// to land `alive` (the walk raises the closure). The batch reply is
/// asserted 200 — a refusal here is the test's bug, not the subject.
pub(crate) fn pin_and_wait(socket: &Path, names: &[&str]) {
    let list = serde_json::json!({ "names": names }).to_string();
    let (head, body) = post_json(socket, "/pin", &list);
    assert!(
        head.starts_with("HTTP/1.1 2"),
        "the pin verb lands: {head} {body}"
    );
    for name in names {
        wait_for_process(socket, name, |p| p["state"] == "alive");
    }
}

/// THE DEGRADED WIRE WORD: the externally-tagged object —
/// `{"degraded": cause}` — with `cause` reading `"check"` (the
/// continuous probe's verdict) or `"dependency"` (the dep-watchdog's
/// landing). The tests speak the shape, never a bare string.
pub(crate) fn is_degraded(p: &Value, cause: &str) -> bool {
    p["state"] == serde_json::json!({ "degraded": cause })
}

pub(crate) fn processes(socket: &Path) -> Value {
    let (_, body) = get(socket, "/processes");
    serde_json::from_str(&body).expect("the snapshot parses")
}

/// One process's summary object out of the snapshot.
pub(crate) fn summary<'a>(snapshot: &'a Value, name: &str) -> &'a Value {
    summary_opt(snapshot, name).unwrap_or_else(|| panic!("{name} is in the snapshot"))
}

/// The fallible variant — a process may legitimately be missing while the
/// harness is still waiting for it.
pub(crate) fn summary_opt<'a>(snapshot: &'a Value, name: &str) -> Option<&'a Value> {
    snapshot["processes"]
        .as_array()
        .expect("processes array")
        .iter()
        .find(|process| process["name"] == name)
}

/// Poll until `predicate` holds for the named process's summary, or
/// panic. Boot/spawn/death are fast but not instant. Returns the last
/// body text (for raw-string assertions).
pub(crate) fn wait_for_process(socket: &Path, name: &str, predicate: impl Fn(&Value) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(8);
    let mut last = Value::Null;
    while Instant::now() < deadline {
        let snapshot = processes(socket);
        last = snapshot.clone();
        if summary_opt(&snapshot, name).is_some_and(&predicate) {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("{name} never satisfied the predicate; last snapshot: {last}");
}

/// Poll `GET /screen?process={name}` until the process's OWN stored
/// geometry holds (rows, cols) — the resize seat's posts take a few
/// round trips (claim → grant → verb write → the apply task's landing),
/// and a single GET races them.
pub(crate) fn wait_for_screen(socket: &Path, name: &str, rows: u16, cols: u16) -> ScreenGeometry {
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut last = String::new();
    while Instant::now() < deadline {
        let (_, body) = get(socket, &format!("/screen?process={name}"));
        last = body;
        let geometry: ScreenGeometry = serde_json::from_str(&last).expect("parse the geometry");
        if geometry.rows == rows && geometry.cols == cols {
            return geometry;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("the geometry never reached {rows}×{cols}; last: {last}");
}

/// The visible text of one dump line: the escape sequences (SGR runs,
/// cursor restores) stripped — what a human reads on that line.
/// The row's text with any leading ANSI escape sequences stripped —
/// the dump's render carries SGR state (the previous row's dim reset)
/// at row starts, and the column-0 assertions below care only about
/// where the TEXT begins.
pub(crate) fn flush_left(row: &str) -> &str {
    let mut text = row;
    while text.starts_with('\u{1b}') {
        let Some(end) = text.find('m') else { break };
        text = &text[end + 1..];
    }
    text.trim_start_matches(' ')
}

pub(crate) fn visible_text(line: &str) -> String {
    let mut out = String::new();
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            // CSI form: ESC + `[` intro, parameter bytes (0x20..=0x3F),
            // then a final byte (0x40..=0x7E) closes the sequence.
            if chars.peek() == Some(&'[') {
                chars.next();
            }
            for next in chars.by_ref() {
                if ('\u{40}'..='\u{7e}').contains(&next) {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Poll the output dump until it contains the marker (the first bytes
/// land ~100ms after spawn — a single GET races them). The poll rides
/// `?history=true`: the wait speaks the whole stored screen — a marker
/// that scrolled past stays found — and the returned text is the full
/// stream the count and ordering assertions read.
pub(crate) fn wait_for_dump(socket: &Path, name: &str, marker: &str) -> String {
    // 10s: the gate is generous, the failure is real — the poll is
    // truth-waiting (the marker's arrival), the deadline only has to
    // outlive a full-suite load's spawn-plus-first-line cost.
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut dump = String::new();
    while Instant::now() < deadline {
        let (_, fresh) = get(socket, &format!("/processes/{name}/output?history=true"));
        dump = fresh;
        if dump.contains(marker) {
            return dump;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("{name}'s dump never contained {marker:?}; last: {dump}");
}

/// Open an SSE route and keep the stream open: consumes the HTTP head
/// (headers are `\r\n`), then reads one bare-`\n` SSE frame.
pub(crate) fn open_sse_and_read_frame(socket: &Path, route: &str) -> (UnixStream, String, String) {
    let (mut stream, head) = open_sse(socket, route);
    let frame = read_one_sse_frame(&mut stream);
    (stream, head, frame)
}

/// Open an SSE route and keep the stream open, consuming ONLY the
/// HTTP head — for routes with no opening frame (`/sse/events` is
/// pure broadcast; `/sse/output` speaks an opening snapshot).
pub(crate) fn open_sse(socket: &Path, route: &str) -> (UnixStream, String) {
    let mut stream = UnixStream::connect(socket).expect("connect for SSE");
    stream
        .write_all(format!("GET {route} HTTP/1.1\r\nHost: necroproc\r\n\r\n").as_bytes())
        .expect("write the request");
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("set a read timeout");
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        stream.read_exact(&mut byte).expect("head byte");
        head.push(byte[0]);
        if head.ends_with(b"\r\n\r\n") {
            break;
        }
    }
    let head = String::from_utf8_lossy(&head).into_owned();
    (stream, head)
}

/// Open the octet route (`GET /stream/{name}/output`), consuming the
/// HTTP head; the body reads through the de-chunking [`OctetReader`].
pub(crate) fn open_octet(socket: &Path, route: &str) -> (OctetReader, String) {
    let mut stream = UnixStream::connect(socket).expect("connect for the octet route");
    stream
        .write_all(format!("GET {route} HTTP/1.1\r\nHost: necroproc\r\n\r\n").as_bytes())
        .expect("write the request");
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("set a read timeout");
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        stream.read_exact(&mut byte).expect("head byte");
        head.push(byte[0]);
        if head.ends_with(b"\r\n\r\n") {
            break;
        }
    }
    let head = String::from_utf8_lossy(&head).into_owned();
    (OctetReader::new(stream), head)
}

/// The chunked body's parser state.
enum ChunkState {
    /// A chunk-size line is next.
    Size,
    /// The named number of payload bytes are next.
    Payload(usize),
    /// The payload ended; its `\r\n` is next.
    PayloadEnd,
    /// The terminal `0` chunk rode through; only trailer bytes remain.
    Trailers,
}

/// THE DE-CHUNKING READER — `open_sse`'s twin for the octet route.
/// HTTP/1.1 chunked framing is the TRANSPORT's, never the tape's: the
/// contract (no application framing) is about SSE fields and base64,
/// and this reader strips the transport's own envelope so a test
/// compares the RAW bytes the pump broadcast. Each `OutputChunk` is
/// exactly one HTTP chunk, so needles stay contiguous in the clean
/// stream.
pub(crate) struct OctetReader {
    stream: UnixStream,
    raw: Vec<u8>,
    clean: Vec<u8>,
    state: ChunkState,
    ended: bool,
}

impl OctetReader {
    fn new(stream: UnixStream) -> Self {
        Self {
            stream,
            raw: Vec::new(),
            clean: Vec::new(),
            state: ChunkState::Size,
            ended: false,
        }
    }

    /// Fold raw bytes through the chunk parser into `clean`.
    fn pump(&mut self) {
        loop {
            match self.state {
                ChunkState::Size => {
                    let Some(pos) = self.raw.windows(2).position(|w| w == b"\r\n") else {
                        return;
                    };
                    let line = String::from_utf8_lossy(&self.raw[..pos]).into_owned();
                    self.raw.drain(..pos + 2);
                    let size = usize::from_str_radix(line.trim(), 16).expect("chunk size hex");
                    self.state = if size == 0 {
                        self.ended = true;
                        ChunkState::Trailers
                    } else {
                        ChunkState::Payload(size)
                    };
                }
                ChunkState::Payload(left) => {
                    if self.raw.is_empty() {
                        return;
                    }
                    let take = left.min(self.raw.len());
                    self.clean.extend_from_slice(&self.raw[..take]);
                    self.raw.drain(..take);
                    if take == left {
                        self.state = ChunkState::PayloadEnd;
                    } else {
                        self.state = ChunkState::Payload(left - take);
                    }
                }
                ChunkState::PayloadEnd => {
                    if self.raw.len() < 2 {
                        return;
                    }
                    assert_eq!(
                        &self.raw[..2],
                        b"\r\n",
                        "the chunk boundary holds: {}",
                        String::from_utf8_lossy(&self.raw[..8.min(self.raw.len())])
                    );
                    self.raw.drain(..2);
                    self.state = ChunkState::Size;
                }
                ChunkState::Trailers => return,
            }
        }
    }

    /// Read until the needle appears in the de-chunked bytes; the
    /// whole clean stream comes back for further asserts.
    pub(crate) fn read_until(&mut self, needle: &[u8]) -> &[u8] {
        self.stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .expect("set a read timeout");
        loop {
            if self.clean.windows(needle.len()).any(|w| w == needle) {
                return &self.clean;
            }
            assert!(!self.ended, "the tape ended before {needle:?} arrived");
            let mut buf = [0u8; 1024];
            let n = self.stream.read(&mut buf).expect("tape bytes");
            assert!(n > 0, "the tape EOF'd before {needle:?} arrived");
            self.raw.extend_from_slice(&buf[..n]);
            self.pump();
        }
    }

    /// The clean bytes so far.
    pub(crate) fn clean(&self) -> &[u8] {
        &self.clean
    }
}

/// The `data:` payload of a captured SSE frame (the raw stream may carry
/// HTTP chunk framing around it — search, don't prefix-strip).
pub(crate) fn sse_data(frame: &str) -> &str {
    let start = frame.find("data: ").expect("data line") + "data: ".len();
    let rest = &frame[start..];
    let end = rest.find('\n').expect("data line ends");
    &rest[..end]
}

/// Read one more SSE frame from an open stream (bare-`\n` framing).
pub(crate) fn read_one_sse_frame(stream: &mut UnixStream) -> String {
    let mut frame = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        stream.read_exact(&mut byte).expect("frame byte");
        frame.push(byte[0]);
        if frame.ends_with(b"\n\n") {
            return String::from_utf8_lossy(&frame).into_owned();
        }
    }
}

/// Read one SSE frame, TOLERATING SILENCE: `None` — nothing arrived
/// within the timeout (the stream idles; keep waiting); `Some("")` —
/// the body ENDED (the chunked terminator — or a raw EOF; a released
/// process's source is gone); `Some(frame)` — a frame. The release
/// proof's reader.
pub(crate) fn read_frame_tolerant(stream: &mut UnixStream) -> Option<String> {
    stream
        .set_read_timeout(Some(Duration::from_millis(400)))
        .expect("set the read timeout");
    let mut frame = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        match stream.read(&mut byte) {
            Ok(0) => return Some(String::new()),
            Ok(_) => {
                frame.push(byte[0]);
                if frame.ends_with(b"\n\n") {
                    return Some(String::from_utf8_lossy(&frame).into_owned());
                }
                // The body's END: HTTP/1.1 keep-alive holds the socket
                // open past a finished response, so the terminating
                // chunk IS the EOF.
                if frame.ends_with(b"0\r\n\r\n") {
                    return Some(String::new());
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => return None,
            Err(err) => panic!("frame byte: {err}"),
        }
    }
}

/// Base64 decode for SSE payloads — the same standard-alphabet wire
/// encoding the daemon emits (tests decode with their own tiny table so
/// the assertion needs no external crate).
pub(crate) fn crate_decode(encoded: &str) -> Vec<u8> {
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

/// Drive the async rpc client from the sync harness bodies: a private
/// current-thread runtime per call, torn down when the future completes.
pub(crate) fn block_on<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("build the test runtime")
        .block_on(future)
}

/// The gated cast: postgres holds its TCP bind back 1200ms behind a
/// port check, so a pin of web holds `waiting-healthy-deps` for a
/// real second-plus while the row's live truth stands beneath.
pub(crate) fn write_gated_config(dir: &Path, socket: &Path, port: u16) -> PathBuf {
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let path = dir.join("necroproc.yaml");
    std::fs::write(
        &path,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: postgres\n    cmd: {poltergeist}\n    args: [--tcp-bind-port, {port}, --tcp-bind-delay, 1200]\n    check:\n      port:\n        host: 127.0.0.1\n        port: {port}\n  - name: web\n    cmd: {poltergeist}\n    args: [--stdout-text, web-up, --stdout-every, 500]\n    depends_on: [postgres]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");
    path
}

// === The read-only CLI verbs — the REAL binary as a child
// === process (scrubbed HOME, own group), against the REAL daemon.

/// A CLI child: scrubbed env (same skeleton as [`spawn_daemon`] — the
/// HOME anchor is what points the client's config discovery at the
/// test's config file), its own process group so tests can signal it
/// like a user's ctrl-c.
pub(crate) fn spawn_cli(home: &Path, args: &[&str], env_overrides: &[(&str, &str)]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_necroproc"));
    command
        .args(args)
        .env_clear()
        .env("HOME", home)
        .env("PATH", "/usr/bin:/bin")
        .env("TMPDIR", home)
        .process_group(0)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (key, value) in env_overrides {
        command.env(key, value);
    }
    command
}

/// Run a short-lived verb to completion.
pub(crate) fn run_cli(home: &Path, args: &[&str]) -> std::process::Output {
    run_cli_env(home, args, &[])
}

/// Run a short-lived verb with env overrides (the knob layers a test
/// steers: the socket env, the glyph env).
pub(crate) fn run_cli_env(
    home: &Path,
    args: &[&str],
    env_overrides: &[(&str, &str)],
) -> std::process::Output {
    spawn_cli(home, args, env_overrides)
        .output()
        .expect("run the CLI verb")
}

/// Poll the pipe until `needle` arrives — or panic with what did.
pub(crate) fn wait_pipe(pipe: &Pipe, needle: &str, secs: u64) {
    let deadline = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < deadline {
        if pipe.contains(needle) {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("{needle} never arrived; got: {}", pipe.text());
}

/// Poll a CLI child to exit within `secs` — a follower only ends when
/// signaled, so a hang here is the test's own bug.
pub(crate) fn wait_exit(child: &mut std::process::Child, secs: u64) -> std::process::ExitStatus {
    let deadline = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < deadline {
        if let Ok(Some(status)) = child.try_wait() {
            return status;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("the CLI child never exited");
}

/// The tail/dump/attach testbed: monk chants three lines then goes
/// silent (settled screen for history assertions); herald chants
/// forever — both rise with the daemon (the birth law).
pub(crate) fn write_monk_config(dir: &Path, socket: &Path) -> PathBuf {
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let path = dir.join("necroproc.yaml");
    std::fs::write(
        &path,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: monk\n    cmd: {poltergeist}\n    args: [--stdout-text, monk-rune, --stdout-every, 100, --stdout-count, 3]\n  - name: herald\n    cmd: {poltergeist}\n    args: [--stdout-text, herald-verse, --stdout-every, 200]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");
    path
}

/// Pin monk and wait for its three lines to reach the server screen.
pub(crate) fn settle_monk(socket: &Path) {
    post_json(socket, "/pin", r#"{"names":["monk"]}"#);
    wait_for_process(socket, "monk", |p| p["state"] == "alive");
    wait_for_dump(socket, "monk", "monk-rune");
    // The dump contains the FIRST line; the remaining two land within a
    // couple of --stdout-every ticks. Wait them out so "silent" is true
    // silence, not mid-chant.
    std::thread::sleep(Duration::from_millis(400));
}

// ── the config ledger: the watcher, pending, apply, discard ──
//
// The law: apply swaps the pointer and runs THE DIFF over the catalog
// (removals RELEASED, additions INSTALLED, kept processes classified —
// execution changes restart IN-PLACE, the sync-only family swaps
// silently); nothing beyond the diff's named actions runs. The manual
// take-effect paths — restart/revive/summon — re-derive from the
// synced views. The birth law: an alive attempt keeps its birth
// instruction — its postmortem requiem and its kill grace speak birth
// until it retires.

/// Poll `GET /config/pending` until it leaves `none` (the watcher's
/// debounce is sub-second, but the fs latency is not ours to assume).
/// Returns the parsed response body.
pub(crate) fn wait_for_pending(socket: &Path) -> Value {
    wait_for_pending_where(socket, |pending| pending["pending"]["status"] != "none")
}

/// The same poll with a caller's predicate — a newer edit's pending
/// lags the file write by the debounce window, and a pending that is
/// ALREADY non-`none` never goes back to `none` between edits, so
/// edits-after-edits wait on CONTENT, not on the status leaving none.
pub(crate) fn wait_for_pending_where(socket: &Path, predicate: impl Fn(&Value) -> bool) -> Value {
    // 10s: the watcher's 250ms debounce plus a full-suite load's
    // scheduling noise — the gate is generous, the failure is real.
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let (_, body) = get(socket, "/config/pending");
        let parsed: Value = serde_json::from_str(&body).expect("the pending parses");
        if predicate(&parsed) {
            return parsed;
        }
        assert!(
            Instant::now() < deadline,
            "the pending never satisfied the wait; last: {body}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The swap tests' fixture: three processes the edit bends —
/// `runner` (pinned, prints `runner-verse` forever), `idler`
/// (never pinned, prints `idler-verse`), `third` (never pinned).
pub(crate) fn write_ledger_config(dir: &Path, socket: &Path, poltergeist: &str) -> PathBuf {
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: runner\n    cmd: {poltergeist}\n    args: [--stdout-text, runner-verse, --stdout-every, \"200\"]\n  - name: idler\n    cmd: {poltergeist}\n    args: [--stdout-text, idler-verse, --stdout-every, \"200\"]\n  - name: third\n    cmd: {poltergeist}\n    args: [--stdout-text, third-verse, --stdout-every, \"200\"]\n",
            socket.display()
        ),
    )
    .expect("write the ledger config");
    config
}

// === The verb progress streams: the control verbs' streamed face. ===
// The same POST with `Accept: text/event-stream` follows the walk —
// `validated` names the targets, the stages land as the walk passes
// them, and the terminal carries the verb's own reply (or the failure's
// verdict). The plain JSON faces above are untouched.

/// Open a control verb's streamed face: `POST` + the stream Accept, the
/// head consumed, the body left open for frames.
pub(crate) fn open_progress(socket: &Path, route: &str, body: &str) -> (UnixStream, String) {
    let mut stream = UnixStream::connect(socket).expect("connect for the progress stream");
    let request = format!(
        "POST {route} HTTP/1.1\r\nHost: necroproc\r\nContent-Type: application/json\r\nAccept: text/event-stream\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    stream
        .write_all(request.as_bytes())
        .expect("write the request");
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .expect("set the read timeout");
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        stream.read_exact(&mut byte).expect("head byte");
        head.push(byte[0]);
        if head.ends_with(b"\r\n\r\n") {
            break;
        }
    }
    let head = String::from_utf8_lossy(&head).into_owned();
    (stream, head)
}

/// One progress frame decoded to its wire WORD: the stage frames are
/// bare hyphenated strings (`"waiting-kill"`), the payload frames are
/// objects keyed by their variant (`{"validated": …}` / `{"success": …}`
/// / `{"failure": …}`) — the house dialect.
pub(crate) fn progress_word(frame: &str) -> String {
    let data = sse_data(frame);
    let value: Value = serde_json::from_str(data).expect("the frame's payload parses as JSON");
    if let Some(word) = value.as_str() {
        return word.to_owned();
    }
    if let Some(object) = value.as_object() {
        for key in ["validated", "success", "failure"] {
            if object.contains_key(key) {
                return key.to_owned();
            }
        }
    }
    panic!("unrecognizable progress frame: {data}");
}

/// The `validated` frame's directly-affected set, in request order —
/// the armed pairs' names (each target carries its preset beside the
/// name; the swarm tests that want the presets read the objects).
pub(crate) fn progress_targets(frame: &str) -> Vec<String> {
    progress_targets_full(frame)
        .into_iter()
        .map(|(name, _)| name)
        .collect()
}

/// The `validated` frame's (name, preset) pairs, in request order —
/// the swarm's resolution on the record.
pub(crate) fn progress_targets_full(frame: &str) -> Vec<(String, Option<String>)> {
    let data = sse_data(frame);
    let value: Value = serde_json::from_str(data).expect("the frame's payload parses as JSON");
    value["validated"]
        .as_array()
        .expect("validated carries the target list")
        .iter()
        .map(|target| {
            (
                target["name"].as_str().expect("a target's name").to_owned(),
                target["preset"].as_str().map(str::to_owned),
            )
        })
        .collect()
}

/// The terminal frame's payload object (`{"success": …}` /
/// `{"failure": {node, reason}}`), parsed.
pub(crate) fn progress_terminal(frame: &str) -> Value {
    let data = sse_data(frame);
    let value: Value = serde_json::from_str(data).expect("the frame's payload parses as JSON");
    value
        .as_object()
        .filter(|object| object.contains_key("success") || object.contains_key("failure"))
        .map(|object| Value::Object(object.clone()))
        .expect("the terminal frame carries its payload object")
}

/// Read progress frames until the terminal, returning the wire words in
/// order (the terminal included) and the terminal frame itself (its
/// payload decodes to the verb's receipt).
pub(crate) fn read_to_terminal(stream: &mut UnixStream) -> (Vec<String>, String) {
    let mut words = Vec::new();
    loop {
        let frame = read_one_sse_frame(stream);
        let word = progress_word(&frame);
        let terminal = word == "success" || word == "failure";
        words.push(word);
        if terminal {
            return (words, frame);
        }
    }
}

/// A config where api's production preset depends on postgres (both
/// poltergeist streamers — real PTY children with identifiable output).
pub(crate) fn write_forest_config(dir: &Path, socket: &Path) -> PathBuf {
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let path = dir.join("necroproc.yaml");
    std::fs::write(
        &path,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: postgres\n    cmd: {poltergeist}\n    args: [--stdout-text, wal-flush, --stdout-every, 200]\n  - name: redis\n    cmd: {poltergeist}\n    args: [--stdout-text, cache-warm, --stdout-every, 200]\n  - name: api\n    presets:\n      - name: production\n        cmd: {poltergeist}\n        args: [--stdout-text, server-up, --stdout-every, 200]\n        depends_on: [postgres]\n      - name: debug\n        cmd: {poltergeist}\n        args: [--stdout-text, debug-verse, --stdout-every, 200]\n        depends_on: [redis]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");
    path
}

pub(crate) fn spawn_cli_pty(home: &Path, args: &[&str], rows: u16, cols: u16) -> PtyRun {
    spawn_cli_pty_env(home, args, rows, cols, &[])
}

pub(crate) fn spawn_cli_pty_env(
    home: &Path,
    args: &[&str],
    rows: u16,
    cols: u16,
    env: &[(&str, &str)],
) -> PtyRun {
    let pair = native_pty_system()
        .openpty(PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        })
        .expect("open the pty pair");
    let mut command = CommandBuilder::new(env!("CARGO_BIN_EXE_necroproc"));
    for arg in args {
        command.arg(arg);
    }
    command.cwd(home);
    command.env_clear();
    command.env("HOME", home);
    command.env("PATH", "/usr/bin:/bin");
    command.env("TMPDIR", home);
    // A real terminal always speaks its type — the scrubbed env leaves
    // TERM unset, and a TERM-less pty is the one thing a terminal
    // detector (indicatif's bars) reads as "no terminal".
    command.env("TERM", "xterm-256color");
    for &(key, value) in env {
        command.env(key, value);
    }
    let child = pair
        .slave
        .spawn_command(command)
        .expect("spawn the cli on the pty");
    drop(pair.slave);
    let reader = pair
        .master
        .try_clone_reader()
        .expect("clone the pty reader");
    let captured = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&captured);
    let reader_thread = std::thread::spawn(move || {
        let mut reader = reader;
        let mut chunk = [0u8; 4096];
        loop {
            match reader.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => sink
                    .lock()
                    .expect("the capture lock cannot be poisoned")
                    .extend_from_slice(&chunk[..n]),
                Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(2));
                }
                Err(err) if err.kind() == std::io::ErrorKind::Interrupted => {}
                Err(err) => panic!("reading the pty failed: {err}"),
            }
        }
    });
    PtyRun {
        child,
        captured,
        master: pair.master,
        reader_thread,
    }
}

/// The pty's screen as the terminal would show it: the raw capture
/// decoded whole through the shared decoder at the SAME geometry, so
/// the assertion reads cells, not bytes.
pub(crate) fn pty_text(captured: &Arc<Mutex<Vec<u8>>>, rows: u16, cols: u16) -> String {
    let guard = captured
        .lock()
        .expect("the capture lock cannot be poisoned");
    crate::common::decode::text(&guard[..], rows, cols)
}

/// Poll the rendered pty screen until every needle shows — the
/// frame-after-frame poll is the human eyeball, machine-paced.
pub(crate) fn wait_pty(captured: &Arc<Mutex<Vec<u8>>>, rows: u16, cols: u16, needles: &[&str]) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let screen = pty_text(captured, rows, cols);
        if needles.iter().all(|needle| screen.contains(needle)) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "the screen never rendered {needles:?} — so far: {screen:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Notches of the wheel into a viewer: the SGR mouse sequences
/// (`ESC[<64;…M` up, `ESC[<65;…M` down), the bytes a terminal sends
/// once the window has taken the wheel over. Each notch is one input
/// event — three rows (the wheel's law).
pub(crate) fn wheel(writer: &mut impl std::io::Write, notches: usize, up: bool) {
    let byte: &[u8] = if up {
        b"\x1b[<64;40;10M"
    } else {
        b"\x1b[<65;40;10M"
    };
    for _ in 0..notches {
        writer
            .write_all(byte)
            .expect("wheel a notch into the viewer");
    }
}

// === The streamed verbs' tree face — the REAL binary on a REAL
// === terminal (the pty): the two-stream mirror end to end. The bars
// === ride stderr while stdout stays chrome-free; the same verbs
// === under PIPES meet the plain face (the degradation law).

/// Poll the RAW capture until every needle has been DRAWN — the bars'
/// own bytes are the ground truth of what the terminal received. (The
/// decode of a spinner's relative-move redraws drifts across the
/// padded lines; the bytes never lie, and the conclusion's decoded
/// screen — after the bars clear — decodes clean.)
pub(crate) fn wait_pty_raw(captured: &Arc<Mutex<Vec<u8>>>, needles: &[&str]) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let bytes = captured.lock().expect("the capture lock").clone();
        let raw = String::from_utf8_lossy(&bytes).into_owned();
        if needles.iter().all(|needle| raw.contains(needle)) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "the pty never received {needles:?} — so far: {raw:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// A CLI verb under a REAL pty of explicit geometry — the
/// cursor-addressing assertions need a terminal, not a pipe: bytes are
/// read back raw and decoded through the same engine the daemon's
/// screens speak, so assertions read RENDERED cells. A
/// pty master read can answer transiently (empty buffer, interrupt);
/// those retry with a breath — only a true zero-byte read ends the
/// thread.
pub(crate) struct PtyRun {
    pub(crate) child: Box<dyn Child + Send + Sync>,
    pub(crate) captured: Arc<Mutex<Vec<u8>>>,
    pub(crate) master: Box<dyn MasterPty + Send>,
    pub(crate) reader_thread: std::thread::JoinHandle<()>,
}

/// Incrementally-readable piped stdout: a reader thread drains the pipe
/// into a shared buffer, so assertions can poll while the verb streams.
pub(crate) struct Pipe(pub(crate) Arc<Mutex<String>>);

impl Pipe {
    pub(crate) fn take(child: &mut std::process::Child) -> Pipe {
        let mut stdout = child.stdout.take().expect("piped stdout");
        let buffer = Arc::new(Mutex::new(String::new()));
        let shared = Arc::clone(&buffer);
        std::thread::spawn(move || {
            let mut chunk = [0u8; 4096];
            loop {
                match stdout.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        let mut buffer = shared.lock().expect("pipe lock");
                        buffer.push_str(&String::from_utf8_lossy(&chunk[..n]));
                    }
                }
            }
        });
        Pipe(buffer)
    }

    pub(crate) fn text(&self) -> String {
        self.0.lock().expect("pipe lock").clone()
    }

    pub(crate) fn contains(&self, needle: &str) -> bool {
        self.0.lock().expect("pipe lock").contains(needle)
    }
}
