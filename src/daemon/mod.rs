//! Daemon boot: config load, UDS bind, auto-summon re-exec (detached,
//! stdout → `~/.necroproc/daemon.log`), signal handling, graceful shutdown.
//! Wires `server` + `supervisor` together. Filled in phase 7.
