//! E2E: the logging window under a REAL pty, opened the way
//! a user opens it — on a live daemon connection. The testing
//! philosophy — real effects, no seams — means the TUI runs as the
//! actual binary attached to an actual terminal pair: keys are typed
//! into the master side, the pane's bytes are read back raw, and the
//! assertions ride the ANSI discipline itself (alt-screen enter/leave)
//! plus the rendered chrome (title, footer, and the events the ring tee
//! must have carried into the pane). Since 15 the window opens only on
//! a connection (the connect story: discovery, retry/backoff, auto-summon),
//! so every window test raises its own daemon first (`common`) — a test
//! that leaned on the TUI's auto-summon would orphan a daemon behind
//! its assertions; the summon path gets its own test with its own
//! cleanup.

#[path = "../common/mod.rs"]
mod common;

mod bare;
mod categories;
mod circles;
mod config;
mod configs;
mod conflicts;
mod dashboard;
mod dialog;
mod guards;
mod helpers;
mod herdr;
mod herdr_app;
mod hints;
mod hooks;
mod logging;
mod monitor;
mod operations;
mod pane;
mod picker;
mod probe_bytes;
mod ritual;
mod screen;
mod seal;
mod search;
mod seats;
mod settings;
mod shutdown;
mod splash;
mod tabs;
mod tasks;
mod theme;
mod version;
