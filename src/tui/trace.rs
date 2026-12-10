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
/// symbols AND background colors, plus the right edge's last four
/// columns row by row (the non-blank rows only) — the
/// flicker-hunter's per-flush fingerprint, styles included: a
/// backdrop vanishing is a style pop, and this must see it.
pub(crate) fn summarize(buffer: &ratatui::buffer::Buffer) -> String {
    fn bg_byte(bg: Option<ratatui::prelude::Color>) -> u8 {
        use ratatui::prelude::Color;
        match bg {
            None => 0,
            Some(Color::Reset) => 1,
            Some(Color::Black) => 2,
            Some(Color::Red) => 3,
            Some(Color::Green) => 4,
            Some(Color::Yellow) => 5,
            Some(Color::Blue) => 6,
            Some(Color::Magenta) => 7,
            Some(Color::Cyan) => 8,
            Some(Color::Gray) => 9,
            Some(Color::DarkGray) => 10,
            Some(Color::LightRed) => 11,
            Some(Color::LightGreen) => 12,
            Some(Color::LightYellow) => 13,
            Some(Color::LightBlue) => 14,
            Some(Color::LightMagenta) => 15,
            Some(Color::LightCyan) => 16,
            Some(Color::White) => 17,
            Some(Color::Indexed(i)) => 32u8.wrapping_add(i % 32),
            Some(Color::Rgb(..)) => 31,
        }
    }
    let mut hash: u64 = 0xcbf2_9f48_4222_325f;
    for y in 0..buffer.area.height {
        for x in 0..buffer.area.width {
            let cell = &buffer[(x, y)];
            for byte in cell.symbol().as_bytes() {
                hash ^= u64::from(*byte);
                hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
            }
            hash ^= u64::from(bg_byte(cell.style().bg));
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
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
