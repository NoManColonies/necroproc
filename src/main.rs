//! Thin clap entry: parse, dispatch, exit. Command handlers live in their
//! domain modules (main stays a dispatcher;
//! clap structs move to `cli/args.rs` only if they outgrow parsing + dispatch).

use std::future::Future;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::Args;
use clap::Parser;
use clap::Subcommand;
use clap::ValueEnum;

use necroproc::cli;
use necroproc::cli::glyphs;
use necroproc::cli::style::Styles;
use necroproc::util::logging::LogFormat;

// `#[global_allocator]` is set per bin root, not in lib.
#[global_allocator]
static GLOBAL: tikv_jemallocator::Jemalloc = tikv_jemallocator::Jemalloc;

/// Spawn, pin, and stop processes — one config, one socket.
#[derive(Debug, Parser)]
#[command(name = "necroproc", version, about)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Pin processes: select their presets (two-phase: selection first,
    /// then a gated topological start of the dependency closure)
    Pin {
        /// Process names to pin
        #[arg(value_name = "NAME")]
        names: Vec<String>,
        /// Pin every member of these categories (comma-delimited) — the
        /// daemon resolves each against the respected config's registry.
        /// Names and categories are exclusive; `--preset` is ignored
        /// under this flag.
        #[arg(long, value_name = "CATEGORIES")]
        categories: Option<String>,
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
        /// Unpin every member of these categories (comma-delimited) — the
        /// daemon resolves each against the respected config's registry.
        /// Names and categories are exclusive.
        #[arg(long, value_name = "CATEGORIES")]
        categories: Option<String>,
        #[command(flatten)]
        client: ClientArgs,
    },
    /// Restart a process in place: kill, then start again with a fresh attempt
    Restart {
        /// Process names to restart
        #[arg(value_name = "NAME")]
        names: Vec<String>,
        #[command(flatten)]
        client: ClientArgs,
    },
    /// Revive every crashed process in one batch (each rite its own walk)
    Revive {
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
    /// Dump a process's current screen (ANSI-colored)
    Dump {
        /// Process to dump
        #[arg(value_name = "NAME")]
        name: String,
        /// Prepend the stored scrollback before the current screen
        #[arg(long)]
        history: bool,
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
    /// The config ledger's verbs: the pre-flight, the acknowledge,
    /// the rejection, the manual rescan
    Config {
        #[command(subcommand)]
        command: ConfigCommand,
    },
    /// Emit the config JSON Schema (for the YAML LSP mapping)
    Schema {
        #[command(flatten)]
        client: ClientArgs,
    },
    /// Shut the daemon down: release every pin, let the children exit,
    /// then exit
    Shutdown {
        #[command(flatten)]
        client: ClientArgs,
    },
    /// Run the daemon in the foreground (debugging mode: tracing to the terminal;
    /// a client's auto-start re-execs this same subcommand detached)
    Daemon {
        /// tracing output format
        #[arg(long, value_enum, default_value_t = LogFormatArg::Pretty)]
        log_format: LogFormatArg,
        /// Config file path. Search order: `--config` → `./necroproc.yaml`
        /// → the XDG config dir's `necroproc.yaml`
        #[arg(long, value_name = "PATH")]
        config: Option<PathBuf>,
        /// Env file seeded beneath the envy layer (KEY=VALUE lines;
        /// repeatable; values expand against the boot env — a missing
        /// variable refuses the boot)
        #[arg(long, value_name = "PATH")]
        env_file: Vec<PathBuf>,
        /// Default PTY rows for every process screen — used only where
        /// neither `NECROPROC_ROWS` nor the config sets one. The
        /// auto-exec'er (the client's auto-summon) passes its own
        /// terminal's height minus the window chrome; without this flag
        /// the hard 24-row floor stands
        #[arg(long, value_name = "N")]
        default_parser_row: Option<u16>,
        /// Default PTY columns for every process screen — the same
        /// default rung as `--default-parser-row`, sourced from the
        /// auto-exec'er's terminal width
        #[arg(long, value_name = "N")]
        default_parser_col: Option<u16>,
    },
    /// Run the terminal UI
    Tui {
        /// How many recent log lines the logging window keeps before the
        /// oldest fall off the far end (default 1000). Wins over the
        /// `NECROPROC_RING_CAPACITY` env var and the config's
        /// `ui.ring_capacity`; a value outside 1–1,000,000 skips the layer
        #[arg(long, value_name = "N")]
        ring_capacity: Option<usize>,
        /// Which process the monitor pane shows. Defaults to the first
        /// configured one; a name that is not in the daemon's catalog
        /// fails before any window opens. (Live switching arrives with the
        /// process picker.)
        #[arg(long, value_name = "NAME")]
        process: Option<String>,
        #[command(flatten)]
        client: ClientArgs,
    },
    /// The tree, bare: the dashboard's tree view alone — no strip, no
    /// horde line, no table, no rules — with its own hint footer;
    /// raises no pane subscriptions and aims at nothing, so it
    /// coexists with a running full TUI
    Tree {
        /// How many recent log lines the logging window keeps before the
        /// oldest fall off the far end (default 1000). Wins over the
        /// `NECROPROC_RING_CAPACITY` env var and the config's
        /// `ui.ring_capacity`; a value outside 1–1,000,000 skips the layer
        #[arg(long, value_name = "N")]
        ring_capacity: Option<usize>,
        #[command(flatten)]
        client: ClientArgs,
    },
    /// The table, bare: the dashboard's table view alone — no strip,
    /// no horde line, no tree, no rules — the full catalog with its
    /// stat columns, the hint footer naming the walk and the row's
    /// verb menu; raises no pane subscriptions (the stats stream
    /// beside the raise is the one live wire it adds) and aims at
    /// nothing, so it coexists with a running full TUI
    Tabular {
        /// How many recent log lines the logging window keeps before the
        /// oldest fall off the far end (default 1000). Wins over the
        /// `NECROPROC_RING_CAPACITY` env var and the config's
        /// `ui.ring_capacity`; a value outside 1–1,000,000 skips the layer
        #[arg(long, value_name = "N")]
        ring_capacity: Option<usize>,
        #[command(flatten)]
        client: ClientArgs,
    },
}

/// The `config` verb family's subcommands. All four share the family's
/// connect law: one probe, no summon — with no daemon, `verify` judges
/// the file alone and the other three do nothing (the note, exit 0).
/// The client flags ride each subcommand (`config verify --config …`
/// reads left to right).
#[derive(Debug, Subcommand)]
enum ConfigCommand {
    /// The pre-flight: is the edited config valid, and is anything
    /// pending? Three faces — nothing pending, a change awaits (the
    /// digest), or the broken file's verdict verbatim (exit non-zero)
    Verify {
        #[command(flatten)]
        client: ClientArgs,
    },
    /// Apply the pending config change — the diff runs: removals
    /// released, additions installed, execution changes restarted
    /// in place
    Apply {
        #[command(flatten)]
        client: ClientArgs,
    },
    /// Throw the pending config change away (the file on disk stays)
    Discard {
        #[command(flatten)]
        client: ClientArgs,
    },
    /// Re-run the daemon's config scan on demand — the rescue when
    /// the last pending change was discarded by accident
    Rescan {
        #[command(flatten)]
        client: ClientArgs,
    },
}

/// The flags every client verb shares (daemon parity): where the
/// daemon's config lives — its `server.socket` is where the verb looks
/// for the daemon, and an auto-summon raises the daemon from this very
/// file — and which glyph theme prints.
#[derive(Debug, Args)]
struct ClientArgs {
    /// Config file path. Search order when absent: `./necroproc.yaml`
    /// → the XDG config dir's `necroproc.yaml`
    #[arg(long, value_name = "PATH")]
    config: Option<PathBuf>,
    /// Use Nerd Font glyphs instead of ASCII characters. Wins over the
    /// `NECROPROC_GLYPHS` env var and the config's `ui.glyphs`
    #[arg(long)]
    nerd_font: bool,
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
        Command::Pin {
            names,
            categories,
            preset,
            client,
        } => {
            let glyphs = glyphs::resolve_theme(client.nerd_font, client.config.as_deref());
            client_verb(cli::pin(
                names,
                categories,
                preset,
                glyphs,
                client.config.as_deref(),
            ))
        }
        Command::Unpin {
            names,
            categories,
            client,
        } => {
            let glyphs = glyphs::resolve_theme(client.nerd_font, client.config.as_deref());
            client_verb(cli::unpin(
                names,
                categories,
                glyphs,
                client.config.as_deref(),
            ))
        }
        Command::Restart { names, client } => {
            let glyphs = glyphs::resolve_theme(client.nerd_font, client.config.as_deref());
            client_verb(cli::restart(names, glyphs, client.config.as_deref()))
        }
        Command::Revive { client } => {
            let glyphs = glyphs::resolve_theme(client.nerd_font, client.config.as_deref());
            client_verb(cli::revive(glyphs, client.config.as_deref()))
        }
        Command::Status { client } => {
            let glyphs = glyphs::resolve_theme(client.nerd_font, client.config.as_deref());
            client_verb(cli::status(glyphs, client.config.as_deref()))
        }
        Command::Tail {
            name,
            history,
            client,
        } => client_verb(cli::tail(name, history, client.config.as_deref())),
        Command::Dump {
            name,
            history,
            client,
        } => client_verb(cli::dump(name, history, client.config.as_deref())),
        Command::Attach { name, client } => {
            client_verb(cli::attach(name, client.config.as_deref()))
        }
        Command::Config { command } => {
            // The flags ride each subcommand; the owned pair pulls out
            // first (the dispatch reads it). Then the dispatch — one
            // erased future type, the four verbs' opaque futures
            // unify only under the trait object. No theme resolves
            // here: the config verbs speak no glyphs.
            let config_flag = match &command {
                ConfigCommand::Verify { client }
                | ConfigCommand::Apply { client }
                | ConfigCommand::Discard { client }
                | ConfigCommand::Rescan { client } => client.config.clone(),
            };
            let future: std::pin::Pin<
                Box<dyn std::future::Future<Output = Result<(), necroproc::error::cli::Error>>>,
            > = match command {
                ConfigCommand::Verify { .. } => {
                    Box::pin(cli::config_verify(config_flag.as_deref()))
                }
                ConfigCommand::Apply { .. } => Box::pin(cli::config_apply(config_flag.as_deref())),
                ConfigCommand::Discard { .. } => {
                    Box::pin(cli::config_discard(config_flag.as_deref()))
                }
                ConfigCommand::Rescan { .. } => {
                    Box::pin(cli::config_rescan(config_flag.as_deref()))
                }
            };
            client_verb(future)
        }
        Command::Schema { client: _ } => {
            match necroproc::config::write_schema() {
                Ok(path) => {
                    println!("schema written to {}", path.display());
                    ExitCode::SUCCESS
                }
                Err(err) => {
                    // The error line is one span: glyph, spacing and
                    // message all ride the error role (the blank
                    // coverage for a Nerd glyph's cell overflow comes
                    // free), and anstream strips it when stderr isn't
                    // a canvas.
                    anstream::eprintln!(
                        "{}",
                        Styles::STYLED
                            .error_line(format_args!("could not write the schema: {err}"))
                    );
                    ExitCode::FAILURE
                }
            }
        }
        Command::Shutdown { client } => client_verb(cli::shutdown(client.config.as_deref())),
        Command::Daemon {
            log_format,
            config,
            env_file,
            default_parser_row,
            default_parser_col,
        } => {
            // The daemon actually rises. The sync boot (env
            // seeding, grimoire validation, envy layering) runs first, then
            // the async serve loop owns the process until ctrl-c. The
            // parser defaults are the auto-exec'er's scanned winsize —
            // this process never probes terminals itself.
            match necroproc::daemon::run(
                log_format.into(),
                config.as_deref(),
                &env_file,
                (default_parser_row, default_parser_col),
            ) {
                Ok(()) => ExitCode::SUCCESS,
                Err(err) => {
                    // The daemon is excluded from the glyph layers (it
                    // speaks tracing, not chrome lines), so its boot
                    // failure is plain.
                    eprintln!("error: {err}");
                    ExitCode::FAILURE
                }
            }
        }
        Command::Tui {
            ring_capacity,
            process,
            client,
        } => {
            let glyphs = glyphs::resolve_theme(client.nerd_font, client.config.as_deref());
            let capacity =
                necroproc::tui::resolve_capacity(ring_capacity, client.config.as_deref());
            tui_window(necroproc::tui::run(
                capacity,
                client.config.as_deref(),
                process,
                glyphs,
            ))
        }
        Command::Tree {
            ring_capacity,
            client,
        } => {
            let glyphs = glyphs::resolve_theme(client.nerd_font, client.config.as_deref());
            let capacity =
                necroproc::tui::resolve_capacity(ring_capacity, client.config.as_deref());
            tui_window(necroproc::tui::run_tree(
                capacity,
                client.config.as_deref(),
                glyphs,
            ))
        }
        Command::Tabular {
            ring_capacity,
            client,
        } => {
            let glyphs = glyphs::resolve_theme(client.nerd_font, client.config.as_deref());
            let capacity =
                necroproc::tui::resolve_capacity(ring_capacity, client.config.as_deref());
            tui_window(necroproc::tui::run_tabular(
                capacity,
                client.config.as_deref(),
                glyphs,
            ))
        }
    }
}

/// Run one client role (per-area error enums, one shared exit
/// mapping): Ok is quiet success and any error is one glyph-prefixed
/// error line on stderr and a failure code. The glyph is the static
/// set's stopped eye — themeless — so the error line needs no
/// resolved theme; only the runtime differs per role:
/// the verbs are one request/response each and stay on the current-thread
/// one; the TUI's window takes the multi-threaded runtime its
/// doc always promised — the connect ritual, the event loop, and the
/// live subscriptions share one worker pool.
fn client_verb<E: std::fmt::Display>(future: impl Future<Output = Result<(), E>>) -> ExitCode {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("the client runtime builds");
    role_exit(runtime, future)
}

/// The TUI's role: [`client_verb`]'s exit mapping over the multi-threaded
/// runtime the window rides.
fn tui_window<E: std::fmt::Display>(future: impl Future<Output = Result<(), E>>) -> ExitCode {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("the client runtime builds");
    role_exit(runtime, future)
}

/// The shared tail of both roles: block on the future, map the outcome.
fn role_exit<E: std::fmt::Display>(
    runtime: tokio::runtime::Runtime,
    future: impl Future<Output = Result<(), E>>,
) -> ExitCode {
    match runtime.block_on(future) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            // The error line is chrome: glyph + message in one red+bold
            // span on a canvas, codes stripped when stderr is a pipe or
            // file (anstream). The glyph is the static set's stopped
            // eye — themeless, so this line needs no resolved theme.
            anstream::eprintln!("{}", Styles::STYLED.error_line(&err));
            ExitCode::FAILURE
        }
    }
}
