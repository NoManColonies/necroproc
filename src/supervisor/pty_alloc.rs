//! The pty allocation with a transient-failure retry. The platform's
//! pty table can refuse under load — macOS answers `ENXIO` on a
//! storm of concurrent allocations, fork pressure answers `EAGAIN`/`ENOMEM`
//! — and a raise that dies there never began: no child, no separator,
//! nothing to mourn but the allocation itself. So the ask retries a
//! bounded few times before the attempt is pronounced `spawn_failed`;
//! anything not transient (the real refusals) surfaces at once, and
//! the retry sits entirely BEFORE the raise banner, so a flinched
//! allocation never paints the screen.

use portable_pty::PtySize;
use portable_pty::native_pty_system;

use std::io::Error as IoError;
use std::time::Duration;

/// The asks the allocation gets before the raise gives up. Three:
/// the first usually lands — the storm sightings were one-in-many —
/// and the retries cover the flinch window. FIVE, not three: a
/// co-tenant's own battery stretches the refusal window past a
/// quarter-second (battery 62's census — three legs of `spawn_failed`
/// under a concurrent test run), and the whole window sits before the
/// raise's first banner, so the deeper patience never paints.
const ATTEMPTS: usize = 5;

/// The backoff between asks: 25ms doubling per retry — 25, 50, 100,
/// 200. The refusal window is usually brief (the concurrent
/// allocations drain fast); the ladder covers the stretched one
/// without holding a raise hostage (the whole wait caps under half a
/// second).
const BACKOFF: Duration = Duration::from_millis(25);

/// The errnos a pty allocation may flinch with under load — worth one
/// more ask. Everything else is a real refusal and dies at once.
fn is_transient_io(error: &IoError) -> bool {
    matches!(
        error.raw_os_error(),
        Some(libc::EINTR) | Some(libc::EAGAIN) | Some(libc::ENOMEM) | Some(libc::ENXIO)
    )
}

/// Walk an `anyhow` chain to the `io::Error` at its bottom and judge
/// it. `portable_pty` wraps the platform error, so the errno lives a
/// `source()` hop or two down.
fn is_transient(error: &anyhow::Error) -> bool {
    let mut source: Option<&(dyn std::error::Error + 'static)> = Some(error.as_ref());
    while let Some(err) = source {
        if let Some(io) = err.downcast_ref::<IoError>() {
            return is_transient_io(io);
        }
        source = err.source();
    }
    false
}

/// [`native_pty_system().openpty`] behind the transient retry: up to
/// [`ATTEMPTS`] asks, [`BACKOFF`]-doubling apart, each flinch logged.
/// The last error surfaces when the asks run out — the caller's
/// `PtyOpen` context tells the story as before.
pub(crate) fn openpty_with_retry(size: PtySize) -> anyhow::Result<portable_pty::PtyPair> {
    let mut backoff = BACKOFF;
    let mut last = None;
    for _ in 0..ATTEMPTS {
        match native_pty_system().openpty(size) {
            Ok(pair) => return Ok(pair),
            Err(error) if is_transient(&error) => {
                tracing::warn!(
                    error = %error,
                    "the pty allocation flinched — asking again"
                );
                last = Some(error);
                std::thread::sleep(backoff);
                backoff *= 2;
            }
            Err(error) => return Err(error),
        }
    }
    Err(last.expect("exited the loop only after a failure"))
}

#[cfg(test)]
mod tests;
