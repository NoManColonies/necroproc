//! poltergeist — a noisy test spirit for exercising the supervisor (§14).
//!
//! Placeholder: the real binary (flag table, always-on signal receipts via
//! signal-hook) rises fully in phase 5.
//!
//! No custom global allocator here: the daemon is the long-lived,
//! allocation-heavy role (jemalloc); a test spirit keeps the system one.

#[cfg(not(unix))]
compile_error!("poltergeist is unix-only: it reports Unix signals and runs behind PTYs.");

fn main() {
    println!("👻 poltergeist placeholder — full manifestation arrives in phase 5");
}
