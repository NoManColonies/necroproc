//! THE SCRATCH PROBE (byte layer, flush-exact): drives the slide's
//! trips through a real pty at a realistic glass (40×160), samples
//! the capture's growth against the wall clock, then — for EVERY
//! app-flushed frame — decodes the capture at exactly that instant
//! and compares the intended frame (the app's own flush trace) with
//! what a terminal actually received. Prints, asserts nothing.
use std::io::Write as _;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::time::Duration;
use std::time::SystemTime;
use std::time::UNIX_EPOCH;

use crate::common::*;
use crate::helpers::*;

const ROWS: u16 = 40;
const COLS: u16 = 160;

fn unix_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

/// THE RECEIVED FRAME: the decoded screen's fingerprint — the same
/// hash-and-edge summary the app's flush trace speaks, symbols AND
/// background colors, so the two compare cell for cell, style for
/// style.
fn received(bytes: &[u8], len: usize) -> String {
    fn bg_byte(bg: vt100::Color) -> u8 {
        match bg {
            vt100::Color::Default => 1,
            vt100::Color::Idx(i) => 32u8.wrapping_add(i % 32),
            vt100::Color::Rgb(..) => 31,
        }
    }
    let mut parser = vt100::Parser::new(
        std::num::NonZeroU16::new(ROWS).unwrap(),
        std::num::NonZeroU16::new(COLS).unwrap(),
        0,
    );
    parser.process(&bytes[..len]);
    let screen = parser.screen();
    let mut hash: u64 = 0xcbf2_9f48_4222_325f;
    for row in 0..ROWS {
        for col in 0..COLS {
            let text = screen
                .cell(row, col)
                .map(|cell| cell.contents())
                .unwrap_or("")
                .to_owned();
            for byte in text.as_bytes() {
                hash ^= u64::from(*byte);
                hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
            }
            let bg = screen
                .cell(row, col)
                .map(|cell| bg_byte(cell.bgcolor()))
                .unwrap_or(0);
            hash ^= u64::from(bg);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    let mut edge = String::new();
    for row in 0..ROWS {
        let mut line = String::new();
        for col in (COLS - 4)..COLS {
            let glyph = screen
                .cell(row, col)
                .map(|cell| cell.contents())
                .unwrap_or("?");
            if glyph != " " {
                line.push_str(glyph);
            } else {
                line.push('·');
            }
        }
        if line.chars().any(|c| c != '·') {
            edge.push_str(&format!("r{row}:{line};"));
        }
    }
    format!("h={hash:016x} edge={edge}")
}

#[test]
#[ignore]
fn probe_the_slide_flush_frames() {
    let dir = temp_dir("flush-probe");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_monk(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");
    pin_alive(&dir, &socket, "monk");

    let trace = dir.join("flush-trace.txt");
    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui_at(
        &dir,
        ROWS,
        COLS,
        &[],
        &[("NECRO_TRACE", trace.to_str().unwrap())],
    );
    // THE GEOMETRY PROBE: the first six rows, exactly as decoded —
    // where did the strip go at this glass?
    {
        let guard = captured.lock().unwrap();
        let mut parser = vt100::Parser::new(
            std::num::NonZeroU16::new(ROWS).unwrap(),
            std::num::NonZeroU16::new(COLS).unwrap(),
            0,
        );
        parser.process(&guard[..]);
        for row in 0..ROWS {
            let line: String = (0..60u16)
                .map(|col| {
                    parser
                        .screen()
                        .cell(row, col)
                        .map(|cell| cell.contents())
                        .unwrap_or("?")
                        .to_owned()
                })
                .collect();
            if line.chars().any(|c| c != ' ') {
                println!("ROW{row}: {line}");
            }
        }
    }
    wait_screen_at(&captured, ROWS, COLS, "[1] dashboard");
    let mut writer = master.take_writer().expect("take the pty writer");

    let stop = Arc::new(AtomicBool::new(false));
    let samples: Arc<Mutex<Vec<(u128, usize)>>> = Arc::new(Mutex::new(Vec::new()));
    let sampler = {
        let stop = Arc::clone(&stop);
        let samples = Arc::clone(&samples);
        let captured = Arc::clone(&captured);
        std::thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                let len = captured.lock().unwrap().len();
                samples.lock().unwrap().push((unix_ms(), len));
                std::thread::sleep(Duration::from_millis(2));
            }
        })
    };

    std::thread::sleep(Duration::from_millis(400));
    let t_out = unix_ms();
    writer.write_all(b"2").expect("type 2 into the window");
    writer.flush().expect("flush the trip out");
    std::thread::sleep(Duration::from_millis(600));

    let t_home = unix_ms();
    writer.write_all(b"1").expect("type 1 into the window");
    writer.flush().expect("flush the trip home");
    std::thread::sleep(Duration::from_millis(600));

    let t_flip_arm = unix_ms();
    writer.write_all(b"2").expect("type 2 into the window");
    writer.flush().expect("flush the flip's arm");
    std::thread::sleep(Duration::from_millis(90));
    writer.write_all(b"1").expect("type 1 into the window");
    writer.flush().expect("flush the flip");
    std::thread::sleep(Duration::from_millis(600));

    stop.store(true, Ordering::Relaxed);
    sampler.join().unwrap();
    let _ = child.kill();
    let _ = reader_thread.join();

    let bytes = captured.lock().unwrap().clone();
    let samples = samples.lock().unwrap().clone();
    let flushes: Vec<(u128, String)> = std::fs::read_to_string(&trace)
        .expect("the flush trace exists")
        .lines()
        .filter_map(|line| {
            let rest = line.strip_prefix("FLUSH ")?;
            let (ms, tail) = rest.split_once(' ')?;
            Some((ms.parse::<u128>().ok()?, tail.to_owned()))
        })
        .collect();
    println!(
        "{} flushes traced, {} samples taken",
        flushes.len(),
        samples.len()
    );

    // THE DESYNC REPORT: any flush whose received fingerprint differs
    // from the intended one — anywhere in the run, not just the
    // landing windows. A flush whose received state matches the
    // PREVIOUS intended frame is the capture thread's own lag (the
    // bytes land a sample late), not a desync.
    let mut desync = 0usize;
    let mut lagged = 0usize;
    let mut previous = String::new();
    for (at, intended) in &flushes {
        let Some((_, len)) = samples.iter().find(|(t, _)| *t >= *at) else {
            continue;
        };
        let got = received(&bytes, *len);
        let intended_hash = intended
            .split(" h=")
            .nth(1)
            .and_then(|rest| rest.split(' ').next())
            .unwrap_or("")
            .to_owned();
        let got_hash = got
            .split(' ')
            .next()
            .unwrap_or("")
            .trim_start_matches("h=")
            .to_owned();
        if got_hash != intended_hash {
            if got_hash == previous {
                lagged += 1;
            } else {
                desync += 1;
                if desync <= 12 {
                    println!("DESYNC at {at}: intended {intended_hash} | received {got_hash}");
                }
            }
        }
        previous = intended_hash;
    }
    println!(
        "desynced flushes: {desync} (lagged: {lagged}) of {}",
        flushes.len()
    );

    // THE LANDING WINDOWS: the intended/received edge pairs around
    // each gesture's landing, where the artifact lives.
    let trips = [
        ("trip-out", t_out),
        ("trip-home", t_home),
        ("flip", t_flip_arm),
    ];
    for (name, gesture) in trips {
        println!("== {name}");
        let mut prev_intended = String::new();
        let mut prev_received = String::new();
        let mut previous_text: Option<Vec<Vec<char>>> = None;
        for (at, intended) in &flushes {
            if *at < gesture {
                continue;
            }
            let rel = at - gesture;
            if rel > 400_000 {
                continue;
            }
            let Some((_, len)) = samples.iter().find(|(t, _)| *t >= *at) else {
                continue;
            };
            let got = received(&bytes, *len);
            let intended_hash = intended
                .split(" h=")
                .nth(1)
                .and_then(|rest| rest.split(' ').next())
                .unwrap_or("");
            let got_hash = got.split(' ').next().unwrap_or("").trim_start_matches("h=");
            let mark = if got_hash == intended_hash {
                "ok"
            } else if got_hash == prev_intended || got_hash == prev_received {
                "lag"
            } else {
                "DIFF"
            };
            let edge = got
                .split("edge=")
                .nth(1)
                .unwrap_or("")
                .split(';')
                .filter(|segment| {
                    segment.contains('═') || segment.contains('│') || segment.contains('─')
                })
                .collect::<Vec<_>>()
                .join(";");
            println!("  +{rel}ms {mark} {edge}");
            // THE LANDING DIFF: every cell that changes between this
            // received frame and the one before — the pop, wherever it
            // lives, named row and column.
            let mut parser = vt100::Parser::new(
                std::num::NonZeroU16::new(ROWS).unwrap(),
                std::num::NonZeroU16::new(COLS).unwrap(),
                0,
            );
            parser.process(&bytes[..*len]);
            let screen = parser.screen();
            let text: Vec<Vec<char>> = (0..ROWS)
                .map(|row| {
                    (0..COLS)
                        .map(|col| {
                            screen
                                .cell(row, col)
                                .and_then(|cell| cell.contents().chars().next())
                                .unwrap_or(' ')
                        })
                        .collect()
                })
                .collect();
            if let Some(before) = &previous_text {
                let mut changes = 0usize;
                let mut spoken = String::new();
                for row in 0..ROWS as usize {
                    for col in 0..COLS as usize {
                        if before[row][col] != text[row][col] {
                            changes += 1;
                            if changes <= 10 {
                                spoken.push_str(&format!(
                                    " r{row}c{col}:{}→{}",
                                    before[row][col], text[row][col]
                                ));
                            }
                        }
                    }
                }
                if changes > 0 {
                    println!("      Δ{changes}:{spoken}");
                    if changes > 100 {
                        for row in 3..7usize {
                            let before_row: String = before[row][0..60].iter().collect();
                            let after_row: String = text[row][0..60].iter().collect();
                            println!("      r{row} was: {before_row}");
                            println!("      r{row} now: {after_row}");
                        }
                    }
                }
            }
            previous_text = Some(text);
            prev_intended = intended_hash.to_owned();
            prev_received = got_hash.to_owned();
        }
    }
}
