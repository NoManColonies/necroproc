//! Child-only ED filter. Ghostty decides which screen is active: parse
//! each run before consulting it, then publish the whole transformed
//! read once. No queue request can interleave those operations.

use libghostty_vt::Terminal;
use libghostty_vt::screen::Screen;
use tokio::sync::broadcast;

use crate::entity::OutputChunk;

#[derive(Default)]
pub(super) struct Filter {
    pub(super) attempt: Option<u32>,
    state: State,
}

#[derive(Default, Clone, Copy)]
enum State {
    #[default]
    Ground,
    Escape,
    Csi,
    Display,
    History,
    // OSC also accepts BEL. All strings accept ST (ESC backslash).
    String {
        osc: bool,
        escape: bool,
    },
}

impl State {
    // The only withheld bytes, at most three even for unbounded strings.
    fn pending(self) -> &'static [u8] {
        match self {
            Self::Escape => b"\x1b",
            Self::Csi => b"\x1b[",
            Self::Display => b"\x1b[2",
            Self::History => b"\x1b[3",
            _ => b"",
        }
    }
}

impl Filter {
    pub(super) fn finish(
        &mut self,
        terminal: &mut Terminal<'_>,
        tx: &broadcast::Sender<OutputChunk>,
    ) {
        let tail = std::mem::take(self).state.pending();
        if !tail.is_empty() {
            super::parse_and_fan_out(terminal, OutputChunk::from(tail.to_vec()), tx);
        }
    }

    pub(super) fn feed(
        &mut self,
        terminal: &mut Terminal<'_>,
        bytes: &[u8],
        tx: &broadcast::Sender<OutputChunk>,
    ) {
        use State::*;
        let mut out = Vec::with_capacity(bytes.len());
        let mut parsed = 0;
        for &byte in bytes {
            self.state = match (self.state, byte) {
                (String { osc, escape }, _) => {
                    out.push(byte);
                    if matches!(byte, 0x18 | 0x1a)
                        || (osc && byte == 7)
                        || (escape && byte == b'\\')
                    {
                        Ground
                    } else {
                        String {
                            osc,
                            escape: byte == 0x1b,
                        }
                    }
                }
                (state, 0x1b) => {
                    out.extend_from_slice(state.pending());
                    Escape
                }
                (Escape, b']' | b'P' | b'X' | b'^' | b'_') => {
                    out.extend_from_slice(&[0x1b, byte]);
                    String {
                        osc: byte == b']',
                        escape: false,
                    }
                }
                (Escape, b'[') => Csi,
                (Csi, b'2') => Display,
                (Csi, b'3') => History,
                (state @ (Display | History), b'J') => {
                    terminal.vt_write(&out[parsed..]);
                    parsed = out.len();
                    if !matches!(terminal.active_screen(), Ok(Screen::Primary)) {
                        out.extend_from_slice(state.pending());
                        out.push(byte);
                    } else if matches!(state, Display) {
                        out.extend_from_slice(b"\x1b[22J");
                    }
                    Ground
                }
                (state, _) => {
                    out.extend_from_slice(state.pending());
                    out.push(byte);
                    Ground
                }
            };
        }
        if !out.is_empty() {
            terminal.vt_write(&out[parsed..]);
            let _ = tx.send(OutputChunk::from(out));
        }
    }
}
