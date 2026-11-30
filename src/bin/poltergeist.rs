//! poltergeist — a noisy test spirit for exercising the supervisor (§14).
//!
//! Spawned only through test-config processes (everything goes through pin);
//! its flags let integration tests exercise PTY color preservation, env
//! layering, stdin wiring, the SIGTERM → grace → SIGKILL ladder, and clean or
//! sudden deaths. Default behavior with no flags: hold forever, silent —
//! except signal receipts, which are **always reported before reacting**.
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
    /// Milliseconds between stdout lines
    #[arg(long, default_value_t = 500, value_name = "MS")]
    stdout_every: u64,
    /// Number of stdout lines (0 = infinite)
    #[arg(long, default_value_t = 0, value_name = "N")]
    stdout_count: u64,
    /// Text streamed to stderr (no streamer when absent)
    #[arg(long, value_name = "TEXT")]
    stderr_text: Option<String>,
    /// Milliseconds between stderr lines
    #[arg(long, default_value_t = 500, value_name = "MS")]
    stderr_every: u64,
    /// Number of stderr lines (0 = infinite)
    #[arg(long, default_value_t = 0, value_name = "N")]
    stderr_count: u64,
    /// Wrap streamed output in ANSI SGR codes (receipts stay plain)
    #[arg(long)]
    color: bool,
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
    /// Read stdin to EOF (must be instant under the daemon's /dev/null wiring)
    #[arg(long)]
    read_stdin: bool,
    /// Report SIGTERM receipts but ignore them — only SIGKILL completes the kill
    #[arg(long)]
    ignore_term: bool,
    /// Print the full environment at start as sorted KEY=VALUE lines
    #[arg(long)]
    print_env: bool,
    /// Print the tty's winsize once at start — `winsize RxC` (22.5's
    /// born-at-the-geometry proof; the SIGWINCH receipt covers only
    /// changes after this)
    #[arg(long)]
    winsize_at_boot: bool,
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

    // The winsize receipt at boot (22.5): what the tty says NOW — the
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
        // portable-pty has no stdin override — amended §4). With the
        // master writer never taken, NO input can ever arrive: the read
        // here must BLOCK forever, never EOF, never error. A supervisor
        // kill is the only way out.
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

    // Signal receipts, always on: the iterator pattern keeps the handler to a
    // bare write and all printing + reacting on the main loop — no
    // async-signal-safety hazards (§14).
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
            // completes the kill, making the SIGTERM → grace → SIGKILL ladder
            // visible end-to-end.
            SIGTERM if args.ignore_term => {}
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

/// `--exit-code` defaults contextually (§14): 1 for `--crash-after`, 0 for
/// `--exit-after`; explicit always wins.
fn resolve_exit_code(explicit: Option<i32>, crashing: bool) -> i32 {
    explicit.unwrap_or(if crashing { 1 } else { 0 })
}

/// A timer on a detached thread calling `process::exit` (§14) — works even
/// while the main thread sits in the signal loop.
fn die_after(secs: u64, code: i32) {
    thread::spawn(move || {
        thread::sleep(Duration::from_secs(secs));
        process::exit(code);
    });
}

/// Stream `count` copies of the (already colored) line to the chosen stream,
/// `every` milliseconds apart; `count == 0` streams forever. `println!`/
/// `eprintln!` lock per call, so receipts on the main thread never wait on a
/// streamer's sleep.
fn spawn_streamer(text: String, every_ms: u64, count: u64, color: bool, to_stderr: bool) {
    let line = stream_line(&text, color.then_some(if to_stderr { "35" } else { "36" }));
    thread::spawn(move || {
        let mut emitted = 0;
        loop {
            if to_stderr {
                eprintln!("{line}");
            } else {
                println!("{line}");
            }
            emitted += 1;
            if count != 0 && emitted >= count {
                break;
            }
            thread::sleep(Duration::from_millis(every_ms));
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
    use super::resolve_exit_code;
    use super::signal_name;
    use super::sorted_env_lines;
    use super::stream_line;
    use signal_hook::consts::SIGHUP;
    use signal_hook::consts::SIGINT;
    use signal_hook::consts::SIGTERM;
    use signal_hook::consts::SIGWINCH;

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
