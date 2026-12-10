//! THE SCRATCH INSTRUMENT: the env-gated flush trace — every draw's
//! INTENDED frame (the content hash and the right edge's own text) at
//! the exact wall-clock instant the bytes went out. The byte-side
//! probe decodes the pty capture at these instants and compares:
//! intended versus received. Removed with the verdict.
use std::io::Write;
use std::path::PathBuf;
use std::sync::OnceLock;

static PATH: OnceLock<Option<PathBuf>> = OnceLock::new();

pub(crate) fn scratch(line: &str) {
    let path = PATH.get_or_init(|| std::env::var_os("NECRO_TRACE").map(PathBuf::from));
    if let Some(path) = path
        && let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
    {
        let _ = writeln!(file, "{line}");
    }
}

/// THE INTENDED FRAME: the whole buffer's FNV-1a over the cells'
/// symbols, and the right edge's last four columns row by row (the
/// non-blank rows only) — the flicker-hunter's per-flush fingerprint.
pub(crate) fn summarize(buffer: &ratatui::buffer::Buffer) -> String {
    let mut hash: u64 = 0xcbf2_9f48_4222_325f;
    for y in 0..buffer.area.height {
        for x in 0..buffer.area.width {
            for byte in buffer[(x, y)].symbol().as_bytes() {
                hash ^= u64::from(*byte);
                hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
            }
        }
    }
    let width = buffer.area.width;
    let mut edge = String::new();
    for y in 0..buffer.area.height {
        let mut row = String::new();
        for x in width.saturating_sub(4)..width {
            row.push_str(buffer[(x, y)].symbol());
        }
        if row.chars().any(|c| c != ' ') {
            edge.push_str(&format!("r{y}:{row};"));
        }
    }
    format!("h={hash:016x} edge={edge}")
}
