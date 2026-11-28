//! Thin clap entry: parse, dispatch, exit. Command handlers live in their
//! domain modules as the phases land them (§14: main stays a dispatcher;
//! clap structs move to `cli/args.rs` only if they outgrow parsing + dispatch).

use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;
use clap::Subcommand;
use clap::ValueEnum;

use necroproc::util::logging::LogFormat;

// §14: `#[global_allocator]` is set per bin root, not in lib.
#[global_allocator]
static GLOBAL: tikv_jemallocator::Jemalloc = tikv_jemallocator::Jemalloc;

/// Raise, pin, and banish processes — one grimoire, one socket.
#[derive(Debug, Parser)]
#[command(name = "necroproc", version, about)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Pin processes into the circle: select presets (two-phase: selection
    /// first, then gated topological raising)
    Pin {
        /// Process names to pin
        #[arg(value_name = "NAME")]
        names: Vec<String>,
        /// Pin with this preset instead of each process's first declared one
        #[arg(long, value_name = "PRESET")]
        preset: Option<String>,
    },
    /// Break a pin: a pinned process swaps to unselected; unregistered names
    /// become free top-level roots
    Unpin {
        /// Process names to unpin
        #[arg(value_name = "NAME")]
        names: Vec<String>,
    },
    /// Raise pinned processes that have not risen yet
    Start {
        /// Process names to raise (default: all pending in dependency order)
        #[arg(value_name = "NAME")]
        names: Vec<String>,
    },
    /// Lay a process to rest: SIGTERM, grace window, then SIGKILL
    Stop {
        /// Process names to banish
        #[arg(value_name = "NAME")]
        names: Vec<String>,
    },
    /// Restart a process in place: kill, then raise again with a fresh attempt
    Restart {
        /// Process names to revive
        #[arg(value_name = "NAME")]
        names: Vec<String>,
    },
    /// Print the dependency forest (pin tree + states)
    Status,
    /// Follow a process's live PTY output (docker-logs-follow style)
    Tail {
        /// Process to follow
        #[arg(value_name = "NAME")]
        name: String,
        /// Prepend the stored screen + scrollback before going live
        #[arg(long)]
        history: bool,
    },
    /// Dump a process's whole stored screen (screen + scrollback, ANSI-colored)
    Dump {
        /// Process to dump
        #[arg(value_name = "NAME")]
        name: String,
    },
    /// Raw full-screen render of a process's live output
    Attach {
        /// Process to attach to
        #[arg(value_name = "NAME")]
        name: String,
    },
    /// Emit the config JSON Schema (for the YAML LSP mapping)
    Schema,
    /// Politely lay the daemon itself to rest
    Shutdown,
    /// Run the daemon in the foreground (debugging mode: tracing to the terminal;
    /// auto-summon re-execs this same subcommand detached)
    Daemon {
        /// tracing output format
        #[arg(long, value_enum, default_value_t = LogFormatArg::Pretty)]
        log_format: LogFormatArg,
        /// Config file path. Default resolution (phase 7): `--config` →
        /// `./necroproc.yaml` → the XDG config dir's `necroproc.yaml`
        #[arg(long, value_name = "PATH")]
        config: Option<PathBuf>,
        /// Env file seeded beneath the envy layer (dotenvy; repeatable)
        #[arg(long, value_name = "PATH")]
        env_file: Vec<PathBuf>,
    },
    /// Summon the TUI scrying glass
    Tui,
}

/// CLI mirror of `util::logging::LogFormat` — keeps the bottom layer free of
/// clap.
#[derive(Clone, Copy, Debug, ValueEnum)]
enum LogFormatArg {
    Pretty,
    Compact,
}

impl From<LogFormatArg> for LogFormat {
    fn from(arg: LogFormatArg) -> Self {
        match arg {
            LogFormatArg::Pretty => Self::Pretty,
            LogFormatArg::Compact => Self::Compact,
        }
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match cli.command {
        Command::Pin { .. } => stub("pin", "12"),
        Command::Unpin { .. } => stub("unpin", "12"),
        Command::Start { .. } => stub("start", "12"),
        Command::Stop { .. } => stub("stop", "12"),
        Command::Restart { .. } => stub("restart", "12"),
        Command::Status => stub("status", "12"),
        Command::Tail { .. } => stub("tail", "12"),
        Command::Dump { .. } => stub("dump", "12"),
        Command::Attach { .. } => stub("attach", "12"),
        Command::Schema => match necroproc::config::write_schema() {
            Ok(path) => {
                println!("📜 schema inscribed at {}", path.display());
                ExitCode::SUCCESS
            }
            Err(err) => {
                eprintln!("💀 could not inscribe the schema: {err}");
                ExitCode::FAILURE
            }
        },
        Command::Shutdown => stub("shutdown", "12"),
        Command::Daemon {
            log_format: _,
            config,
            env_file: _,
        } => {
            // Temporary phase-4 behavior: resolve the grimoire, parse it,
            // validate + normalize it, print the result, exit. The real
            // daemon rises in phase 7 — at which point env layering
            // (log_format, env_file) and this stdout print are replaced by
            // actual boot.
            let path = necroproc::config::resolve_path(config.as_deref());
            let outcome = necroproc::config::load(&path).and_then(|loaded| {
                necroproc::config::normalize(loaded, &necroproc::util::paths::home_dir())
            });
            match outcome {
                Ok(resolved) => {
                    println!("📜 grimoire validated at {}", path.display());
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&resolved)
                            .expect("resolved config serialization cannot fail")
                    );
                    ExitCode::SUCCESS
                }
                Err(err) => {
                    eprintln!("💀 {err}");
                    ExitCode::FAILURE
                }
            }
        }
        Command::Tui => stub("tui", "14–21"),
    }
}

/// A command whose phase has not landed yet: name the crypt, fail cleanly.
fn stub(role: &str, phases: &str) -> ExitCode {
    eprintln!("💀 {role} is still sealed in the crypt — arrives in phase {phases}.");
    ExitCode::FAILURE
}
