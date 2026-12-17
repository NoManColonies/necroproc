//! The owned window's pins (129): the cells a frame is handed and the
//! cursor it carries — on the engine alone, THIS thread, through the
//! product's own reader.

use libghostty_vt::Terminal;

use super::engine;
use crate::screen::dump::cursor;
use crate::screen::size;
use crate::screen::window::Cell;
use crate::screen::window::Paint;
use crate::screen::window::Window;
use crate::screen::window::WindowReader;

/// One frame of a terminal on this thread: a window of its shape,
/// filled by the product's reader, the cursor read beside it.
fn frame(terminal: &Terminal<'_>) -> Window {
    let (rows, cols) = size(terminal);
    let mut window = Window::new(rows, cols);
    WindowReader::new().fill(terminal, &mut window);
    window.set_seat(cursor(terminal), 0, 0);
    window
}

/// THE WINDOW IS THE CHILD'S VIEWPORT, cell for cell: every text, the
/// five attributes the pane's renderer reads and the two colours ride
/// a cell, a blank is a blank, and the cursor is the child's.
#[test]
fn the_window_is_the_childs_viewport_cell_for_cell() {
    let mut terminal = engine(80, 24, super::CAPACITY);
    terminal.vt_write(
        "plain\r\n\x1b[1;31mbold red\x1b[0m \x1b[38;2;1;2;3mtrue\x1b[0m \
         \x1b[7minverse\x1b[0m \x1b[2mdim\x1b[0m \x1b[3mital\x1b[0m \
         \x1b[4mundr\x1b[0m\r\n\x1b[44myellow bg\x1b[0m"
            .as_bytes(),
    );
    let window = frame(&terminal);
    assert_eq!((window.rows(), window.cols()), (24, 80), "the child's grid");

    let cell = |row: u16, col: u16| window.cell(row, col).expect("a cell inside the grid");
    assert_eq!(cell(0, 0).text(), "p");
    assert_eq!(cell(0, 4).text(), "n");
    assert!(
        cell(1, 0).bold() && cell(1, 0).fg() == Paint::Idx(1),
        "bold red"
    );
    assert!(!cell(1, 0).inverse() && cell(1, 0).bg() == Paint::Default);
    assert_eq!(cell(1, 9).text(), "t");
    assert_eq!(
        cell(1, 9).fg(),
        Paint::Rgb(1, 2, 3),
        "truecolor rides whole"
    );
    assert!(!cell(1, 9).bold(), "the reset before it landed");
    assert!(cell(1, 14).inverse(), "inverse");
    assert!(cell(1, 22).dim(), "dim");
    assert!(cell(1, 26).italic(), "italic");
    assert!(cell(1, 31).underline(), "underline");
    assert_eq!(cell(2, 0).text(), "y");
    assert_eq!(cell(2, 0).bg(), Paint::Idx(4), "an indexed background");
    // A blank is a blank — no text, default colours, no attribute.
    // A WRITTEN space is a cell with a space for its text — as in
    // vt100 — in the terminal's default colours.
    assert_eq!(
        *cell(1, 13),
        Cell::new(" ", Paint::Default, Paint::Default, 0),
        "the space between two styled runs carries no style"
    );
    assert_eq!(*cell(2, 9), Cell::blank());
    assert_eq!(*cell(23, 79), Cell::blank());
    assert_eq!(*cell(3, 0), Cell::blank());
    // Past the grid there is no cell.
    assert!(window.cell(24, 0).is_none() && window.cell(0, 80).is_none());
    // The cursor: the live seat, where the child left it.
    assert_eq!(window.cursor(), (2, 9));
}

/// THE WIDE LAW (the bit the bench had no tape for): a two-column
/// cluster is ONE cell carrying [`Cell::WIDE`], and its second column
/// is a blank cell on the window — no text, no style. A cluster with
/// combining marks is one narrow cell.
#[test]
fn a_wide_cluster_takes_two_columns_and_its_spacer_is_blank() {
    let mut terminal = engine(12, 3, super::CAPACITY);
    terminal.vt_write("a中b e\u{301}f".as_bytes());
    let window = frame(&terminal);
    let cell = |col: u16| window.cell(0, col).expect("a cell inside the grid");
    assert_eq!(cell(0).text(), "a");
    assert!(!cell(0).wide());
    assert_eq!(cell(1).text(), "中");
    assert!(cell(1).wide(), "the head of a two-column cluster");
    assert_eq!(
        *cell(2),
        Cell::blank(),
        "the spacer: a blank, not a cell of its own"
    );
    assert_eq!(cell(3).text(), "b");
    assert!(!cell(3).wide());
    assert_eq!(
        cell(5).text(),
        "e\u{301}",
        "a cluster with a combining mark rides whole"
    );
    assert!(!cell(5).wide());
    assert_eq!(cell(6).text(), "f");
    assert_eq!(window.cursor(), (0, 7));
}

/// A CLUSTER IS NEVER CUT: one past the inline room spills to the heap
/// whole — thirty combining marks ride their base.
#[test]
fn a_long_cluster_spills_whole() {
    let mut terminal = engine(80, 3, super::CAPACITY);
    let cluster = format!("e{}", "\u{301}".repeat(30));
    terminal.vt_write(cluster.as_bytes());
    let window = frame(&terminal);
    assert_eq!(
        window.cell(0, 0).expect("the cell").text(),
        cluster,
        "sixty-one bytes, one cell, nothing cut"
    );
}

/// THE BUFFER'S LAW: a handed-back buffer of the same shape is kept —
/// the same allocation — and the one reader overwrites every cell and
/// every seat fact in it; a buffer of another shape is replaced.
#[test]
fn a_buffer_of_the_same_shape_is_kept_and_another_is_replaced() {
    let mut terminal = engine(20, 6, super::CAPACITY);
    terminal.vt_write(b"first\r\nsecond");
    let mut reader = WindowReader::new();
    let first = Window::read(&terminal, &mut reader, None);
    let address = first.buffer_id();
    assert_eq!(text_of(&first, 1), "second");

    // A stale mark in the handed-back buffer, where the engine holds
    // a blank: the next frame writes over it.
    let mut handed_back = first;
    handed_back.put(5, 5, Cell::new("x", Paint::Default, Paint::Default, 0));
    let mut terminal = terminal;
    terminal.vt_write(b"\r\nthird");
    let second = Window::read(&terminal, &mut reader, Some(handed_back));
    assert_eq!(
        second.buffer_id(),
        address,
        "the same allocation, taken again"
    );
    assert_eq!(
        *second.cell(5, 5).expect("the cell"),
        Cell::blank(),
        "no stale mark survives"
    );
    assert_eq!(text_of(&second, 2), "third");
    assert_eq!(second.cursor(), (2, 5), "the seat facts rewritten");

    terminal
        .resize(40, 6, 0, 0)
        .expect("a resize of a live terminal cannot fail");
    let third = Window::read(&terminal, &mut reader, Some(second));
    assert_ne!(third.buffer_id(), address, "another shape, another buffer");
    assert_eq!((third.rows(), third.cols()), (6, 40));
}

/// A window row's text, its trailing blanks trimmed.
fn text_of(window: &Window, row: u16) -> String {
    let mut line: String = (0..window.cols())
        .map(|col| window.cell(row, col).map_or("", |cell| cell.text()))
        .collect();
    while line.ends_with(' ') {
        line.pop();
    }
    line
}
