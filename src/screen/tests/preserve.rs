use super::CAPACITY;
use super::screen;
use super::tape;

#[test]
fn child_clear_at_every_split() {
    let cases: &[(&[u8], &[u8])] = &[
        (b"\x1b[3J\x1b[H\x1b[2J\x1b[2J", b"\x1b[H\x1b[22J\x1b[22J"),
        (b"\x1b[2J\x1b[H\x1b[3J", b"\x1b[22J\x1b[H"),
        (
            b"\x1b[?1049h\x1b[2J\x1b[3J\x1b[?1049l\x1b[2J",
            b"\x1b[?1049h\x1b[2J\x1b[3J\x1b[?1049l\x1b[22J",
        ),
        (
            b"\x1b]0;\x1b[2J\x1b[3J\x07\x1b[2J",
            b"\x1b]0;\x1b[2J\x1b[3J\x07\x1b[22J",
        ),
        (
            b"\x1bPq\x07\x1b[2J\x1b\\\x1b[3J",
            b"\x1bPq\x07\x1b[2J\x1b\\",
        ),
        (
            b"\x1b]0;x\x18\x1b[2J\x1bPq\x1a\x1b[3J",
            b"\x1b]0;x\x18\x1b[22J\x1bPq\x1a",
        ),
    ];
    let raw =
        b"\xff\x00\xfe\x1b[J\x1b[0J\x1b[1J\x1b[?2J\x1b[22J\x1b[2K\x1b[2\x18J\x1b[3\x1aJ\x1b[2";
    for &(input, expected) in cases.iter().chain([(&raw[..], &raw[..])].iter()) {
        for split in 0..=input.len() {
            let (meta, mut rx) = screen(8, 60, CAPACITY);
            let s = &meta.screen;
            assert!(s.feed_filtered(1, input[..split].to_vec()));
            assert!(s.feed_filtered(1, input[split..].to_vec()));
            s.finish_filtered(1);
            let _ = s.text();
            assert_eq!(tape(&mut rx), expected, "split {split} in {input:?}");
        }
    }
}

#[test]
fn child_clear_uses_ghostty_cursor_and_keeps_snapshot_order() {
    let (meta, mut rx) = screen(8, 60, CAPACITY);
    let s = &meta.screen;
    assert!(s.feed_filtered(1, b"old\x1b[4;6H\x1b[2".to_vec()));
    let (mut late, snapshot) = s.subscribe_and_snapshot();
    assert!(snapshot.contains("old"));
    assert_eq!(tape(&mut rx), b"old\x1b[4;6H");
    assert!(s.feed_filtered(1, b"Jnew".to_vec()));
    // ED 22 scrolls one written row off the top; no injected home.
    assert_eq!(s.cursor(), (2, 8));
    assert!(!s.text().contains("old"));
    assert!(s.dump(true).contains("old"));
    assert_eq!(tape(&mut late), b"\x1b[22Jnew");
    assert_eq!(tape(&mut rx), b"\x1b[22Jnew");
}

#[test]
fn child_clear_never_splices_writers() {
    let (meta, mut rx) = screen(8, 60, CAPACITY);
    let s = &meta.screen;
    assert!(s.feed_filtered(1, b"\x1b[2".to_vec()));
    s.banner("Jbanner".into());
    assert!(s.feed_filtered(1, b"J\x1b[3".to_vec()));
    assert!(s.feed_filtered(2, b"J\x1b[".to_vec()));
    s.finish_filtered(1);
    assert!(s.feed_filtered(2, b"2J\x1b".to_vec()));
    s.finish_filtered(2);
    s.hook_output(b"[2J\x1b[3J".to_vec());
    assert!(s.feed(b"\x1b[2J\x1b[3J".to_vec()));
    let _ = s.text();
    assert_eq!(
        tape(&mut rx),
        b"\x1b[2JbannerJ\x1b[3J\x1b[22J\x1b[2J\x1b[3J\x1b[2J\x1b[3J"
    );
}
