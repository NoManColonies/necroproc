//! Thin clap entry: parse, dispatch, exit. Command handlers live in their
//! domain modules (main stays a dispatcher;
//! clap structs move to `cli/args.rs` only if they outgrow parsing + dispatch).

use std::future::Future;
use std::path::PathBuf;
use std::process::ExitCode;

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

/// Spawn, pin, and stop processes — one config, one socket. Bare, the
/// binary IS the terminal UI: the subcommand is optional, and its
/// absence launches the window.
#[derive(Debug, Parser)]
#[command(name = "necroproc", version, about)]
struct Cli {
    /// Config file path. Search order when absent: `NECROPROC_CONFIG`
    /// → `./necroproc.yaml` → the XDG config dir's `necroproc.yaml`
    #[arg(long, global = true, value_name = "PATH")]
    config: Option<PathBuf>,
    /// Client settings file path. Search order when absent:
    /// `NECROPROC_SETTING` → a sibling `necroproc-setting.toml`
    /// beside the config (both files live in the same directory)
    #[arg(long, global = true, value_name = "PATH")]
    setting: Option<PathBuf>,
    /// Use Nerd Font glyphs instead of ASCII characters. Wins over the
    /// `NECROPROC_GLYPHS` env var and the config's `ui.glyphs`
    #[arg(long, global = true)]
    nerd_font: bool,
    /// How many recent log lines the logging window keeps before the
    /// oldest fall off the far end (default 1000). Wins over the
    /// `NECROPROC_RING_CAPACITY` env var and the config's
    /// `ui.ring_capacity`; a value outside 1–1,000,000 skips the layer
    #[arg(long, global = true, value_name = "N")]
    ring_capacity: Option<usize>,
    /// Which process the monitor pane shows. Defaults to the first
    /// configured one; a name that is not in the daemon's catalog
    /// fails before any window opens.
    #[arg(long, value_name = "NAME")]
    process: Option<String>,
    /// Skip the boot splash: the page is the first sight. Wins over
    /// the config's `ui.skip_intro`
    #[arg(long)]
    skip_intro: bool,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Run a task and forward terminal input until it exits
    Exec {
        name: String,
        /// Positional task parameters. Use -- before values beginning with a dash.
        #[arg(value_name = "VALUE")]
        values: Vec<String>,
    },
    /// Stop a running task
    Abort { name: String },
    /// Show a task's latest terminal trail and follow a live run
    Inspect { name: String },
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
    },
    /// Restart a process in place: kill, then start again with a fresh attempt
    Restart {
        /// Process names to restart
        #[arg(value_name = "NAME")]
        names: Vec<String>,
    },
    /// Revive every crashed process in one batch (each rite its own walk)
    Revive,
    /// Print the dependency forest (pin tree + states) — the whole
    /// forest, or one NAME's closure alone
    Status {
        /// Show only this process's closure (an unknown name refuses)
        #[arg(value_name = "NAME")]
        name: Option<String>,
    },
    /// Describe processes and tasks in Markdown — the whole
    /// catalog, or one NAME. Daemon-backed: a cold daemon rises to
    /// answer, so a bare describe works with nothing running
    Describe {
        /// Describe only this process or task (an unknown name refuses)
        #[arg(value_name = "NAME")]
        name: Option<String>,
    },
    /// Follow a process's live PTY output (docker-logs-follow style)
    Tail {
        /// Process to follow
        #[arg(value_name = "NAME")]
        name: String,
        /// Prepend the stored screen + scrollback before going live
        #[arg(long)]
        history: bool,
    },
    /// Dump a process's current screen (ANSI-colored)
    Dump {
        /// Process to dump
        #[arg(value_name = "NAME")]
        name: String,
        /// Prepend the stored scrollback before the current screen
        #[arg(long)]
        history: bool,
    },
    /// Raw full-screen render of a process's live output
    Attach {
        /// Process to attach to
        #[arg(value_name = "NAME")]
        name: String,
    },
    /// The config ledger's verbs: the pre-flight, the acknowledge,
    /// the rejection, the manual rescan and macOS sealing
    Config {
        #[command(subcommand)]
        command: ConfigCommand,
    },
    /// Create, delete, list, migrate, export or import secrets in the OS keychain vault.
    /// Storage is daemon-less; values never ride the wire
    Secret {
        #[command(subcommand)]
        command: SecretCommand,
    },
    /// Emit the config JSON Schema (for the YAML LSP mapping)
    Schema,
    /// Shut the daemon down: release every pin, let the children exit,
    /// then exit
    Shutdown,
    /// Run the daemon in the foreground (debugging mode: tracing to the terminal;
    /// a client's auto-start re-execs this same subcommand detached)
    Daemon {
        /// tracing output format
        #[arg(long, value_enum, default_value_t = LogFormatArg::Pretty)]
        log_format: LogFormatArg,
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
    /// The tree, bare: the dashboard's tree view alone — no strip, no
    /// horde line, no table, no rules — with its own hint footer;
    /// raises no pane subscriptions and aims at nothing, so it
    /// coexists with a running full TUI
    Tree,
    /// The table, bare: the dashboard's table view alone — no strip,
    /// no horde line, no tree, no rules — the full catalog with its
    /// stat columns, the hint footer naming the walk and the row's
    /// verb menu; raises no pane subscriptions (the stats stream
    /// beside the raise is the one live wire it adds) and aims at
    /// nothing, so it coexists with a running full TUI
    Tabular,
}

/// Supported verbs probe once and never summon a daemon. With no
/// daemon, `verify` judges the file alone and the others do nothing.
/// The global flags serve them at both seats (`config verify --config …`
/// reads left to right).
#[derive(Debug, Subcommand)]
enum ConfigCommand {
    /// The pre-flight: is the edited config valid, and is anything
    /// pending? Three faces — nothing pending, a change awaits (the
    /// digest), or the broken file's verdict verbatim (exit non-zero)
    Verify,
    /// Apply the pending config change — the diff runs: removals
    /// released, additions installed, execution changes restarted
    /// in place
    Apply,
    /// Throw the pending config change away (the file on disk stays)
    Discard,
    /// Re-run the daemon's config scan on demand — the rescue when
    /// the last pending change was discarded by accident
    Rescan,
    /// Authenticate and seal the running configuration (macOS only)
    Seal,
    /// Drop the running configuration's seal (macOS only)
    Unseal,
}

/// The vault stays local; only a restart offer needs the daemon.
#[derive(Debug, Subcommand)]
enum SecretCommand {
    /// Write selected secrets from one namespace as plaintext version 2 vault JSON to stdout.
    /// With no names, Space toggles unchecked entries and Enter confirms.
    /// macOS requires device owner authentication before reading the store
    Export {
        /// Select a namespace (default for explicit names; otherwise pick interactively)
        #[arg(short, long, value_name = "NAME")]
        namespace: Option<String>,
        /// Skip the picker, e.g. --export API_KEY TOKEN. May be repeated
        #[arg(long, num_args = 1.., value_name = "NAME", conflicts_with = "names")]
        export: Vec<String>,
        #[arg(value_name = "NAME")]
        names: Vec<String>,
    },
    /// Merge one namespace from version 1 or 2 vault JSON on stdin or --file. Stop older writers
    /// first: import into default automatically migrates legacy secrets and immediately
    /// removes verified originals. macOS requires approval for overwrites
    Import {
        /// Read JSON from this file, leaving terminal input for confirmations
        #[arg(long)]
        file: Option<std::path::PathBuf>,
        /// Replace existing secrets without confirmation (required with piped input)
        #[arg(long)]
        force: bool,
        /// Restart living readers of replaced secrets
        #[arg(long)]
        restart: bool,
    },
    /// Stop older writers first. Copy legacy entries to one vault,
    /// verify it and immediately remove matching originals. Older
    /// binaries lose access. Repeat to retry cleanup only
    Migrate,
    /// Store a value in the OS keychain under NAME: a terminal types
    /// it once, hidden (the buffer that held it is wiped when the
    /// command ends); a pipe IS the value (read to EOF, one trailing
    /// newline trimmed). An existing name asks first at a terminal;
    /// a piped overwrite needs --force. An overwrite is an UPDATE:
    /// the daemon is asked who reads the secret, and the living
    /// readers are offered the batch restart. Legacy stores require
    /// migration before input in default; run `necroproc secret migrate` before
    /// piping into default. Each namespace has its own 64 KiB limit. On macOS
    /// overwrites require device owner approval
    Create {
        /// Vault namespace
        #[arg(short, long, default_value = "default", value_name = "NAME")]
        namespace: String,
        /// The secret's name in the vault
        #[arg(value_name = "NAME")]
        name: String,
        /// Overwrite an existing secret without asking (a pipe
        /// cannot answer)
        #[arg(long)]
        force: bool,
        /// After an overwrite, batch-restart the living processes
        /// that read this secret (asked first at a terminal; a piped
        /// run prints the list and skips)
        #[arg(long)]
        restart: bool,
    },
    /// Remove NAME's value from the keychain — a missing name is a
    /// warning, never a refusal
    Delete {
        /// Vault namespace
        #[arg(short, long, default_value = "default", value_name = "NAME")]
        namespace: String,
        /// The secret's name
        #[arg(value_name = "NAME")]
        name: String,
    },
    /// Read the vault and print only names, sorted, one per line.
    /// Empty prints nothing. Keychain access may prompt
    List,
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
    let Cli {
        config,
        setting,
        nerd_font,
        ring_capacity,
        process,
        skip_intro,
        command,
    } = Cli::parse();
    cli::prompt::install();
    let config = config.as_deref();
    let setting = setting.as_deref();
    match command {
        // Bare `necroproc` IS the TUI: the verb retired, its body is the
        // default arm. The window's knobs are the root's own flags.
        None => {
            let glyphs = glyphs::resolve_theme(nerd_font, config, setting);
            let capacity = necroproc::tui::resolve_capacity(ring_capacity, config, setting);
            // The resolution is the SKIP decision (the flag is
            // `--skip-intro`); the windows speak "play".
            let intro = !necroproc::tui::resolve_intro(skip_intro, config, setting);
            tui_window(necroproc::tui::run(
                capacity, intro, config, setting, process, glyphs,
            ))
        }
        Some(Command::Pin {
            names,
            categories,
            preset,
        }) => {
            let glyphs = glyphs::resolve_theme(nerd_font, config, setting);
            client_verb(cli::pin(names, categories, preset, glyphs, config))
        }
        Some(Command::Unpin { names, categories }) => {
            let glyphs = glyphs::resolve_theme(nerd_font, config, setting);
            client_verb(cli::unpin(names, categories, glyphs, config))
        }
        Some(Command::Restart { names }) => {
            let glyphs = glyphs::resolve_theme(nerd_font, config, setting);
            client_verb(cli::restart(names, glyphs, config))
        }
        Some(Command::Revive) => {
            let glyphs = glyphs::resolve_theme(nerd_font, config, setting);
            client_verb(cli::revive(glyphs, config))
        }
        Some(Command::Status { name }) => {
            let glyphs = glyphs::resolve_theme(nerd_font, config, setting);
            client_verb(cli::status(name, glyphs, config))
        }
        // No theme resolves here: the markdown prints plain — the
        // styled voice stays for the error line (main's own).
        Some(Command::Describe { name }) => client_verb(cli::describe::describe(name, config)),
        Some(Command::Exec { name, values }) => client_exit(cli::task::exec(name, values, config)),
        Some(Command::Abort { name }) => client_verb(cli::task::abort(name, config)),
        Some(Command::Inspect { name }) => client_verb(cli::task::inspect(name, config)),
        Some(Command::Tail { name, history }) => client_verb(cli::tail(name, history, config)),
        Some(Command::Dump { name, history }) => client_verb(cli::dump(name, history, config)),
        Some(Command::Attach { name }) => client_verb(cli::attach(name, config)),
        Some(Command::Config { command }) => match command {
            // No theme resolves here: the config verbs speak no glyphs.
            ConfigCommand::Verify => client_verb(cli::config_verify(config, setting)),
            ConfigCommand::Apply => client_verb(cli::config_apply(config)),
            ConfigCommand::Discard => client_verb(cli::config_discard(config)),
            ConfigCommand::Rescan => client_verb(cli::config_rescan(config)),
            ConfigCommand::Seal => client_verb(cli::seal::run(config, true)),
            ConfigCommand::Unseal => client_verb(cli::seal::run(config, false)),
        },
        Some(Command::Secret { command }) => match command {
            SecretCommand::Export {
                export,
                names,
                namespace,
            } => client_verb(cli::secret::export(
                namespace,
                if export.is_empty() { names } else { export },
            )),
            SecretCommand::Import {
                file,
                force,
                restart,
            } => {
                let glyphs = glyphs::resolve_theme(nerd_font, config, setting);
                client_verb(cli::secret::import(file, force, restart, config, glyphs))
            }
            SecretCommand::Migrate => client_verb(cli::secret::migrate()),
            // The create verb is the one theme exception: the
            // update's batch restart rides the walks' progress face
            // (delete/list stay plain, the keychain's own English).
            SecretCommand::Create {
                namespace,
                name,
                force,
                restart,
            } => {
                let glyphs = glyphs::resolve_theme(nerd_font, config, setting);
                client_verb(cli::secret::create(
                    namespace, name, force, restart, config, glyphs,
                ))
            }
            SecretCommand::Delete { namespace, name } => {
                client_verb(cli::secret::delete(namespace, name))
            }
            SecretCommand::List => client_verb(cli::secret::list()),
        },
        Some(Command::Schema) => {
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
        Some(Command::Shutdown) => client_verb(cli::shutdown(config)),
        Some(Command::Daemon {
            log_format,
            env_file,
            default_parser_row,
            default_parser_col,
        }) => {
            // The daemon actually rises. The sync boot (env
            // seeding, grimoire validation, envy layering) runs first, then
            // the async serve loop owns the process until ctrl-c. The
            // parser defaults are the auto-exec'er's scanned winsize —
            // this process never probes terminals itself.
            match necroproc::daemon::run(
                log_format.into(),
                config,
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
        Some(Command::Tree) => {
            let glyphs = glyphs::resolve_theme(nerd_font, config, setting);
            let capacity = necroproc::tui::resolve_capacity(ring_capacity, config, setting);
            let intro = !necroproc::tui::resolve_intro(skip_intro, config, setting);
            tui_window(necroproc::tui::run_tree(
                capacity, intro, config, setting, glyphs,
            ))
        }
        Some(Command::Tabular) => {
            let glyphs = glyphs::resolve_theme(nerd_font, config, setting);
            let capacity = necroproc::tui::resolve_capacity(ring_capacity, config, setting);
            let intro = !necroproc::tui::resolve_intro(skip_intro, config, setting);
            tui_window(necroproc::tui::run_tabular(
                capacity, intro, config, setting, glyphs,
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
    client_exit(async { future.await.map(|()| ExitCode::SUCCESS) })
}

fn client_exit<E: std::fmt::Display>(
    future: impl Future<Output = Result<ExitCode, E>>,
) -> ExitCode {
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
    role_exit(runtime, async { future.await.map(|()| ExitCode::SUCCESS) })
}

/// The shared tail of both roles: block on the future, map the outcome.
fn role_exit<E: std::fmt::Display>(
    runtime: tokio::runtime::Runtime,
    future: impl Future<Output = Result<ExitCode, E>>,
) -> ExitCode {
    match runtime.block_on(future) {
        Ok(code) => code,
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

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use super::Cli;

    #[test]
    fn exec_values_keep_global_flags_and_require_a_separator_for_dashes() {
        use clap::Parser;
        let cli = Cli::try_parse_from([
            "necroproc",
            "exec",
            "job",
            "a",
            "b",
            "--config",
            "cfg",
            "--",
            "-x",
            "--config",
        ])
        .unwrap();
        assert_eq!(cli.config.unwrap(), std::path::Path::new("cfg"));
        let Some(super::Command::Exec { values, .. }) = cli.command else {
            panic!()
        };
        assert_eq!(values, ["a", "b", "-x", "--config"]);
        for (verb, value) in [("exec", "-x"), ("abort", "a"), ("inspect", "a")] {
            assert!(Cli::try_parse_from(["necroproc", verb, "job", value]).is_err());
        }
    }

    #[test]
    fn tasks_have_three_single_name_verbs() {
        for (verb, about) in [
            ("exec", "forward terminal input"),
            ("abort", "Stop a running task"),
            ("inspect", "latest terminal trail"),
        ] {
            let cli = Cli::command();
            assert!(
                cli.find_subcommand(verb)
                    .unwrap()
                    .get_about()
                    .unwrap()
                    .to_string()
                    .contains(about)
            );
            assert!(
                cli.clone()
                    .try_get_matches_from(["necroproc", verb, "job"])
                    .is_ok()
            );
            assert!(cli.try_get_matches_from(["necroproc", verb]).is_err());
        }
    }

    #[test]
    fn export_accepts_groups_but_each_flag_needs_a_name() {
        let parse = |args: &[&str]| {
            Cli::command().try_get_matches_from(
                ["necroproc", "secret", "export"]
                    .into_iter()
                    .chain(args.iter().copied()),
            )
        };
        assert!(parse(&[]).is_ok());
        assert!(parse(&["--export"]).is_err());
        assert!(parse(&["--export", "a", "--export"]).is_err());
        assert!(parse(&["a", "--export", "b"]).is_err());
        let cli = parse(&["--export", "a", "b", "--export", "c"]).unwrap();
        let export = cli
            .subcommand_matches("secret")
            .unwrap()
            .subcommand_matches("export")
            .unwrap();
        assert_eq!(
            export
                .get_many::<String>("export")
                .unwrap()
                .collect::<Vec<_>>(),
            ["a", "b", "c"]
        );
    }

    /// The secret family's help texts, pinned where the family
    /// lives: the abouts are the verbs' contract with a reader — the
    /// doors (typed once / piped), the wipe-at-the-end, the
    /// warning-not-refusal, the sorted list — with `--force` named
    /// as the piped overwrite's answer.
    #[test]
    fn the_secret_family_speaks_its_help_texts() {
        let mut cli = Cli::command();
        let secret = cli
            .find_subcommand_mut("secret")
            .expect("the secret family is a root verb");
        let about = secret.get_about().expect("the family's about").to_string();
        assert!(about.contains("daemon-less"), "{about}");

        let migrate = secret.find_subcommand("migrate").expect("migration help");
        let about = migrate.get_about().unwrap().to_string();
        assert!(about.contains("immediately remove"), "{about}");
        assert!(about.contains("lose access"), "{about}");

        let create = secret
            .find_subcommand_mut("create")
            .expect("create is a family verb");
        let about = create.get_about().expect("create's about").to_string();
        assert!(about.contains("types it once"), "{about}");
        assert!(about.contains("wiped"), "{about}");
        assert!(about.contains("--force"), "{about}");
        assert!(about.contains("necroproc secret migrate"), "{about}");
        assert!(
            create
                .get_arguments()
                .any(|argument| argument.get_id() == "force"),
            "the flag exists"
        );

        let delete = secret
            .find_subcommand_mut("delete")
            .expect("delete is a family verb");
        let about = delete.get_about().expect("delete's about").to_string();
        assert!(about.contains("warning, never a refusal"), "{about}");

        let list = secret
            .find_subcommand_mut("list")
            .expect("list is a family verb");
        let about = list.get_about().expect("list's about").to_string();
        assert!(about.contains("sorted"), "{about}");
    }
}
