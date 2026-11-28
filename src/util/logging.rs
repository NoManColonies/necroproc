//! tracing initialization per role (§14):
//! - daemon → non-blocking appender to **stdout** (auto-summon redirects
//!   stdout to `~/.necroproc/daemon.log`; foreground mode shows the terminal),
//!   guarded by a `WorkerGuard` the daemon holds for its whole life;
//! - CLI → plain **stderr** writer (stdout stays clean for `tail`/`dump`);
//! - TUI → ring-buffer tee, arriving with the TUI phases (§14).

use tracing_appender::non_blocking::WorkerGuard;
use tracing_subscriber::EnvFilter;

/// Daemon tracing format (§12: `--log-format pretty|compact`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogFormat {
    Pretty,
    Compact,
}

/// Initialize daemon logging; returns the guard that must be held for the
/// process's whole life (dropping it flushes and shuts the worker down).
pub fn init_daemon(format: LogFormat) -> WorkerGuard {
    let filter = env_filter("info");
    let (writer, guard) = tracing_appender::non_blocking(std::io::stdout());
    let builder = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(writer);
    match format {
        LogFormat::Pretty => builder.pretty().init(),
        LogFormat::Compact => builder.compact().init(),
    }
    guard
}

/// Initialize CLI logging: themes and errors to stderr, `RUST_LOG`-tunable.
pub fn init_cli() {
    tracing_subscriber::fmt()
        .with_env_filter(env_filter("warn"))
        .with_writer(std::io::stderr)
        .init();
}

/// `RUST_LOG` if set, else the role's default level.
fn env_filter(default: &str) -> EnvFilter {
    EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(default))
}
