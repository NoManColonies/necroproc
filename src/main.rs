//! Thin clap entry: parse, dispatch, exit. Command handlers live in their
//! domain modules as the phases land them (§14: main stays a dispatcher;
//! clap structs move to `cli/args.rs` only if they outgrow parsing + dispatch).

use std::future::Future;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::Args;
use clap::Parser;
use clap::Subcommand;
use clap::ValueEnum;

use necroproc::cli;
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
        #[command(flatten)]
        client: ClientArgs,
    },
    /// Break a pin: a pinned process swaps to unselected; unregistered names
    /// become free top-level roots
    Unpin {
        /// Process names to unpin
        #[arg(value_name = "NAME")]
        names: Vec<String>,
        #[command(flatten)]
        client: ClientArgs,
    },
    /// Raise pinned processes that have not risen yet
    Start {
        /// Process names to raise (default: all pending in dependency order)
        #[arg(value_name = "NAME")]
        names: Vec<String>,
        #[command(flatten)]
        client: ClientArgs,
    },
    /// Lay a process to rest: SIGTERM, grace window, then SIGKILL
    Stop {
        /// Process names to banish
        #[arg(value_name = "NAME")]
        names: Vec<String>,
        #[command(flatten)]
        client: ClientArgs,
    },
    /// Restart a process in place: kill, then raise again with a fresh attempt
    Restart {
        /// Process names to revive
        #[arg(value_name = "NAME")]
        names: Vec<String>,
        #[command(flatten)]
        client: ClientArgs,
    },
    /// Print the dependency forest (pin tree + states)
    Status {
        #[command(flatten)]
        client: ClientArgs,
    },
    /// Follow a process's live PTY output (docker-logs-follow style)
    Tail {
        /// Process to follow
        #[arg(value_name = "NAME")]
        name: String,
        /// Prepend the stored screen + scrollback before going live
        #[arg(long)]
        history: bool,
        #[command(flatten)]
        client: ClientArgs,
    },
    /// Dump a process's whole stored screen (screen + scrollback, ANSI-colored)
    Dump {
        /// Process to dump
        #[arg(value_name = "NAME")]
        name: String,
        #[command(flatten)]
        client: ClientArgs,
    },
    /// Raw full-screen render of a process's live output
    Attach {
        /// Process to attach to
        #[arg(value_name = "NAME")]
        name: String,
        #[command(flatten)]
        client: ClientArgs,
    },
    /// Emit the config JSON Schema (for the YAML LSP mapping)
    Schema,
    /// Politely lay the daemon itself to rest
    Shutdown {
        #[command(flatten)]
        client: ClientArgs,
    },
    /// Run the daemon in the foreground (debugging mode: tracing to the terminal;
    /// auto-summon re-execs this same subcommand detached)
    Daemon {
        /// tracing output format
        #[arg(long, value_enum, default_value_t = LogFormatArg::Pretty)]
        log_format: LogFormatArg,
        /// Config file path. Search order: `--config` → `./necroproc.yaml`
        /// → the XDG config dir's `necroproc.yaml`
        #[arg(long, value_name = "PATH")]
        config: Option<PathBuf>,
        /// Env file seeded beneath the envy layer (dotenvy; repeatable)
        #[arg(long, value_name = "PATH")]
        env_file: Vec<PathBuf>,
    },
    /// Summon the TUI scrying glass
    Tui {
        #[command(flatten)]
        client: ClientArgs,
    },
}

/// The flag every client verb shares (daemon parity): where the daemon's
/// config lives. Its `server.socket` is where the verb looks for the
/// daemon, and an auto-summon raises the daemon from this very file.
#[derive(Debug, Args)]
struct ClientArgs {
    /// Config file path. Search order when absent: `./necroproc.yaml`
    /// → the XDG config dir's `necroproc.yaml`
    #[arg(long, value_name = "PATH")]
    config: Option<PathBuf>,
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
    let parsed = Cli::parse();
    match parsed.command {
        Command::Pin { .. } => stub("pin", "12"),
        Command::Unpin { .. } => stub("unpin", "12"),
        Command::Start { .. } => stub("start", "12"),
        Command::Stop { .. } => stub("stop", "12"),
        Command::Restart { .. } => stub("restart", "12"),
        Command::Status { client } => client_verb(cli::status(client.config.as_deref())),
        Command::Tail {
            name,
            history,
            client,
        } => client_verb(cli::tail(name, history, client.config.as_deref())),
        Command::Dump { name, client } => client_verb(cli::dump(name, client.config.as_deref())),
        Command::Attach { name, client } => {
            client_verb(cli::attach(name, client.config.as_deref()))
        }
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
        Command::Shutdown { .. } => stub("shutdown", "12"),
        Command::Daemon {
            log_format,
            config,
            env_file,
        } => {
            // Phase 7: the daemon actually rises. The sync boot (env
            // seeding, grimoire validation, envy layering) runs first, then
            // the async serve loop owns the process until ctrl-c.
            match necroproc::daemon::run(log_format.into(), config.as_deref(), &env_file) {
                Ok(()) => ExitCode::SUCCESS,
                Err(err) => {
                    eprintln!("💀 {err}");
                    ExitCode::FAILURE
                }
            }
        }
        Command::Tui { .. } => stub("tui", "14–21"),
    }
}

/// A command whose phase has not landed yet: name the crypt, fail cleanly.
fn stub(role: &str, phases: &str) -> ExitCode {
    eprintln!("💀 {role} is still sealed in the crypt — arrives in phase {phases}.");
    ExitCode::FAILURE
}

/// Run one client verb: a private current-thread runtime (the verbs are
/// async over the rpc client; the TUI gets the multi-threaded one in
/// phase 15), then the shared exit mapping — Ok is quiet success, any
/// [`cli::Error`] is one 💀 line on stderr and a failure code.
fn client_verb(future: impl Future<Output = Result<(), necroproc::error::cli::Error>>) -> ExitCode {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("the client runtime builds");
    match runtime.block_on(future) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("💀 {err}");
            ExitCode::FAILURE
        }
    }
}
