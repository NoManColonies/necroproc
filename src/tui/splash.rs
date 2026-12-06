//! The boot splash — the window's FIRST PAINT, and the boot stage's
//! whole face. One splash per session: the title `necroproc` in big
//! ASCII art ([`ART`], a hardcoded const, sculpted once to the
//! 80-column floor), its fit-content border card — one cell of air
//! hugging the banner — FLOATING centered on the screen, wearing a
//! PURPLE gradient that rotates CLOCKWISE around it for the whole
//! dwell: one ramp ([`RAMP`]: bright white-ish purple falling to
//! dark purple), one full sweep around the perimeter, [`SPIN`] cells
//! per beat, the bright head always falling clockwise from the
//! card's top-left.
//!
//! The engine: `tachyonfx` carries the whole animation — a custom
//! [`fx::effect_fn_buf`] (the exabind idiom: the effect owns the
//! phase, the closure walks the perimeter, one `process` per frame).
//! The card's geometry is plain widgetry — the border never moves;
//! the gradient is the entire show. The carousel beat discipline
//! speaks: one stored deadline per frame ([`FRAME_STEP`], the
//! crate's own animation cadence), no free-running tick, the frames
//! stop the moment the splash retires.
//!
//! THE LAW the stage may not break: **the splash delays nothing**.
//! It is the first paint, rendered instantly while the daemon
//! connection runs underneath, dismissing only when the dwell has
//! elapsed ([`DWELL`]) AND the session's first truth landed (the
//! raise's snapshot); a connect failure yields it at once — the
//! splash never masks a dead daemon, and the entry restores the shell
//! before the error reaches main's ordinary terminal.

use std::future::Future;
use std::time::Duration;

use ratatui::Frame;
use ratatui::Terminal;
use ratatui::backend::Backend;
use ratatui::layout::Rect;
use ratatui::style::Color;
use ratatui::style::Style;
use ratatui::text::Line;
use ratatui::text::Span;
use ratatui::widgets::Block;
use ratatui::widgets::Borders;
use ratatui::widgets::Paragraph;
use snafu::ResultExt;
use tachyonfx::Duration as FxDuration;
use tachyonfx::Effect;
use tachyonfx::fx;

use crate::error::tui;

/// The title, sculpted once (figlet's slant letterforms — every lean
/// a `/`, every horizontal a `_`, the bowls' closures the only `\`)
/// to fit the 80-column floor: five rows, 52 columns at the widest.
/// The goldens pin it — the unit tests hold the const's shape and the
/// rendered centering both.
const ART: &str = r"   ____  ___  ______________  ____  _________  _____
  / __ \/ _ \/ ___/ ___/ __ \/ __ \/ ___/ __ \/ ___/
 / / / /  __/ /__/ /  / /_/ / /_/ / /  / /_/ / /__
/_/ /_/\___/\___/_/   \____/ .___/_/   \____/\___/
                          /_/";

/// The purple ramp, bright falling to dark — one const, the
/// gradient's whole vocabulary. The head is the near-white purple the
/// art itself wears; the third step is Dracula's purple (item nine
/// may re-home the whole ramp into the theme module — one palette
/// home then, no rainbow phase ever).
const RAMP: [Color; 6] = [
    Color::Rgb(0xf5, 0xed, 0xff),
    Color::Rgb(0xd9, 0xb8, 0xff),
    Color::Rgb(0xbd, 0x93, 0xf9),
    Color::Rgb(0x8f, 0x5f, 0xe8),
    Color::Rgb(0x6a, 0x3f, 0xc0),
    Color::Rgb(0x47, 0x2a, 0x85),
];

/// THE DWELL: how long the splash stays once the truth has landed —
/// the plan's "a second or two", one constant. The dismissal gate is
/// dwell AND truth: a fast daemon still waits out the dwell (the art
/// earns its moment), a slow daemon keeps the splash walking (the
/// frames keep animating past [`DWELL`] until the truth lands).
const DWELL: Duration = Duration::from_millis(1200);

/// The splash's frame cadence — the crate's own animation step (the
/// throbber's), aliased here like the progress dialog's [`STEP`]: one
/// vocabulary for every animation beat in the window.
///
/// [`STEP`]: crate::tui::progress::THROB_STEP
const FRAME_STEP: Duration = crate::cli::throb::STEP;

/// The sweep's speed — perimeter cells per beat. One cell a beat
/// crawled; three reads as a living gleam without whirling.
const SPIN: usize = 3;

/// The art's own rect — centered in the given area (integer slack,
/// so the odd remainder falls to the bottom-right as everywhere else
/// in the window). Clipped to the area: a terminal narrower than the
/// floor degrades to a clipped banner, never a panic.
fn art_rect(area: Rect) -> Rect {
    let rows = ART.lines().count() as u16;
    let cols = ART
        .lines()
        .map(|row| row.chars().count())
        .max()
        .unwrap_or(0) as u16;
    Rect {
        x: area.x + area.width.saturating_sub(cols) / 2,
        y: area.y + area.height.saturating_sub(rows) / 2,
        width: cols.min(area.width),
        height: rows.min(area.height),
    }
}

/// The splash's card — the art's bounds inflated one cell: the
/// fit-content border hugging the banner as closely as a border can
/// sit, the whole card floating centered on the screen (the art is
/// centered, so the card around it is too).
fn card_rect(area: Rect) -> Rect {
    let art = art_rect(area);
    Rect {
        x: art.x.saturating_sub(1),
        y: art.y.saturating_sub(1),
        width: art.width.saturating_add(2),
        height: art.height.saturating_add(2),
    }
}

/// The clockwise perimeter gradient — the tachyonfx effect. The
/// effect owns the phase (one notch per `process`); the closure walks
/// the ring's perimeter clockwise from the top-left corner — top
/// left→right, right top→bottom, bottom right→left, left bottom→top
/// — and paints each cell one step of [`RAMP`], the sweep stretched
/// to the whole perimeter (one full bright→dark lap around the
/// border). The phase SUBTRACTS from the perimeter position, so each
/// frame's pattern sits one cell further along the walk than the
/// last — the bright head crawls clockwise, around and around, for
/// the whole dwell.
fn gradient() -> Effect {
    fx::effect_fn_buf(0u32, u32::MAX, |phase: &mut u32, ctx, buf| {
        *phase = phase.saturating_add(1);
        // The shift: the phase times the spin — [`SPIN`] perimeter
        // cells per beat, clockwise.
        let shift = usize::try_from(*phase)
            .unwrap_or(usize::MAX)
            .saturating_mul(SPIN);
        let area = ctx.area;
        let len = perimeter_len(area);
        let mut paint = |pos: usize, x: u16, y: u16| {
            if let Some(cell) = buf.cell_mut((x, y)) {
                // The clockwise walk: the shift moves the pattern
                // toward higher perimeter positions.
                let at = (pos + len - shift % len) % len;
                let step = at * RAMP.len() / len;
                cell.set_fg(RAMP[step]);
            }
        };
        let mut pos = 0usize;
        for x in area.x..area.right() {
            paint(pos, x, area.y);
            pos += 1;
        }
        for y in area.y + 1..area.bottom() {
            paint(pos, area.right() - 1, y);
            pos += 1;
        }
        for x in (area.x..area.right()).rev() {
            paint(pos, x, area.bottom() - 1);
            pos += 1;
        }
        for y in (area.y + 1..area.bottom() - 1).rev() {
            paint(pos, area.x, y);
            pos += 1;
        }
    })
}

/// The perimeter's cell count (corners counted once) — the sweep's
/// denominator.
fn perimeter_len(area: Rect) -> usize {
    let (width, height) = (usize::from(area.width), usize::from(area.height));
    2 * (width + height).saturating_sub(2)
}

/// The splash's own state: the frame tick (the beat's counter) and
/// the gradient effect (the phase's owner). Constructed once per
/// session, painted once per [`FRAME_STEP`].
struct Splash {
    tick: u16,
    ring: Effect,
}

impl Splash {
    fn new() -> Self {
        Self {
            tick: 0,
            ring: gradient(),
        }
    }

    /// One frame, and every frame the same card: the art first —
    /// always, the payload — then its hugging border, then the
    /// rotating sweep. The gradient's `process` rides [`FRAME_STEP`]:
    /// one notch per frame, the beat discipline's arithmetic.
    fn paint(&mut self, frame: &mut Frame) {
        let area = frame.area();
        let art: Vec<Line<'static>> = ART
            .lines()
            .map(|row| Line::from(Span::styled(row, Style::new().fg(RAMP[0]))))
            .collect();
        frame.render_widget(Paragraph::new(art), art_rect(area));
        frame.render_widget(Block::default().borders(Borders::ALL), card_rect(area));
        let step = FxDuration::from_millis(FRAME_STEP.as_millis() as u32);
        self.ring.process(step, frame.buffer_mut(), card_rect(area));
    }
}

/// THE BOOT STAGE: the splash's own select loop — the first stage of
/// the window's two (the main loop takes over at dismissal). The
/// first paint lands before anything waits; the loop then races the
/// boot future (the connect + raise, running underneath) against the
/// frame deadline, re-derived per pass exactly like the main loop's
/// own arms. Dismissal: the dwell elapsed AND the boot landed. A boot
/// failure returns at once — the splash never masks a dead daemon.
/// Generic over the backend (the unit tests drive a `TestBackend`
/// through this very loop) and over the boot's payload (production
/// raises the world; the tests raise nothing).
pub(super) async fn stage<B, T, F>(
    terminal: &mut Terminal<B>,
    boot: &mut Option<F>,
) -> Result<T, tui::Error>
where
    B: Backend<Error = std::io::Error>,
    F: Future<Output = Result<T, tui::Error>> + Unpin,
{
    let mut splash = Splash::new();
    // THE FIRST PAINT — before any await, the art is on the glass.
    terminal
        .draw(|frame| splash.paint(frame))
        .context(tui::IoSnafu {
            action: "draw the splash",
        })?;
    let started = tokio::time::Instant::now();
    let mut truth: Option<T> = None;
    let mut failure: Option<tui::Error> = None;
    loop {
        // The failure gate first: a dead daemon dismisses the splash
        // at once, whatever the dwell says.
        if let Some(err) = failure {
            return Err(err);
        }
        // The dismissal gate: dwell AND truth, both stood.
        if started.elapsed() >= DWELL
            && let Some(pair) = truth.take()
        {
            return Ok(pair);
        }
        // The beat: the next frame's stored deadline, re-derived per
        // pass (the window loop's rebuild discipline — no free tick).
        let deadline = started + FRAME_STEP * (u32::from(splash.tick) + 1);
        let raise = async {
            match boot.as_mut() {
                Some(boot) => boot.await,
                None => std::future::pending::<Result<T, tui::Error>>().await,
            }
        };
        tokio::select! {
            outcome = raise => {
                // The boot settled — the arm retires (the pool of
                // pending arms goes quiet), the gate above answers.
                *boot = None;
                match outcome {
                    Ok(pair) => truth = Some(pair),
                    Err(err) => failure = Some(err),
                }
            }
            _ = tokio::time::sleep_until(deadline) => {
                splash.tick = splash.tick.saturating_add(1);
                terminal.draw(|frame| splash.paint(frame)).context(
                    tui::IoSnafu {
                        action: "advance the splash",
                    },
                )?;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::io;
    use std::rc::Rc;

    use ratatui::Terminal;
    use ratatui::backend::ClearType;
    use ratatui::backend::TestBackend;
    use ratatui::backend::WindowSize;
    use ratatui::layout::Position;
    use ratatui::layout::Size;
    use snafu::IntoError;
    use tokio::time::Duration;

    use super::*;

    /// The tests' clock: every duration below is a virtual-time
    /// fact — the stage loop runs under paused tokio time, and the
    /// assertions name exact frames and exact instants.
    fn io_error() -> io::Error {
        io::Error::other("the boot refused")
    }

    /// A draw-counting wrapper around a real `TestBackend` — the beat
    /// discipline's own meter: how many frames the stage painted is
    /// exactly how many times the backend saw a draw.
    struct Counting {
        inner: TestBackend,
        draws: Rc<Cell<u32>>,
    }

    impl Backend for Counting {
        type Error = io::Error;

        fn draw<'a, I>(&mut self, content: I) -> io::Result<()>
        where
            I: Iterator<Item = (u16, u16, &'a ratatui::buffer::Cell)>,
        {
            self.draws.set(self.draws.get() + 1);
            self.inner.draw(content).map_err(|never| match never {})
        }

        fn hide_cursor(&mut self) -> io::Result<()> {
            self.inner.hide_cursor().map_err(|never| match never {})
        }

        fn show_cursor(&mut self) -> io::Result<()> {
            self.inner.show_cursor().map_err(|never| match never {})
        }

        fn get_cursor_position(&mut self) -> io::Result<Position> {
            self.inner
                .get_cursor_position()
                .map_err(|never| match never {})
        }

        fn set_cursor_position<P: Into<Position>>(&mut self, position: P) -> io::Result<()> {
            self.inner
                .set_cursor_position(position)
                .map_err(|never| match never {})
        }

        fn clear(&mut self) -> io::Result<()> {
            self.inner.clear().map_err(|never| match never {})
        }

        fn clear_region(&mut self, clear_type: ClearType) -> io::Result<()> {
            self.inner
                .clear_region(clear_type)
                .map_err(|never| match never {})
        }

        fn size(&self) -> io::Result<Size> {
            self.inner.size().map_err(|never| match never {})
        }

        fn window_size(&mut self) -> io::Result<WindowSize> {
            self.inner.window_size().map_err(|never| match never {})
        }

        fn flush(&mut self) -> io::Result<()> {
            self.inner.flush().map_err(|never| match never {})
        }
    }

    fn counting_terminal() -> (Terminal<Counting>, Rc<Cell<u32>>) {
        let (inner, draws) = (TestBackend::new(80, 24), Rc::new(Cell::new(0)));
        let terminal = Terminal::new(Counting {
            inner,
            draws: Rc::clone(&draws),
        })
        .expect("the terminal");
        (terminal, draws)
    }

    /// THE ART'S SHAPE: every row on the 80-column floor, every glyph
    /// single-width ASCII (the palette law's own constraint), the
    /// banner tall enough to be a banner.
    #[test]
    fn the_art_fits_the_floor_and_stays_single_width() {
        let rows: Vec<&str> = ART.lines().collect();
        assert_eq!(rows.len(), 5, "the sculpt is five rows");
        for row in &rows {
            assert!(row.chars().count() <= 80, "row on the floor: {row:?}");
            assert!(row.is_ascii(), "single-width ASCII only: {row:?}");
        }
        let cols = rows.iter().map(|row| row.chars().count()).max();
        assert_eq!(cols, Some(52), "the widest row");
    }

    /// THE FIRST PAINT, pinned: frame 0 is the COMPLETE card — the
    /// banner centered, the fit-content border hugging it (one cell
    /// of air), the whole card floating centered, the sweep already
    /// one notch in.
    #[test]
    fn the_first_paint_is_the_complete_card() {
        let mut splash = Splash::new();
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("the terminal");
        terminal.draw(|frame| splash.paint(frame)).expect("frame 0");
        let screen = terminal.backend().buffer();
        // 5 rows × 52 cols → the art at x = 14, y = 9; the card hugs
        // it: x = 13, y = 8, 54 × 7 — floating centered ((80−54)/2
        // and (24−7)/2 land on the same numbers).
        let (x, y) = (14, 9);
        assert_eq!(screen[(x, y)].symbol(), " ", "air before the banner");
        let mut text = String::new();
        for row in y..y + 5 {
            for col in x..x + 52 {
                text.push(screen[(col, row)].symbol().chars().next().unwrap_or(' '));
            }
            text.push('\n');
        }
        for row in ART.lines() {
            assert!(text.contains(row), "the sculpt row rendered: {row:?}");
        }
        // The banner wears the ramp's bright head.
        assert_eq!(screen[(x, y)].style().fg, Some(RAMP[0]));
        // The card framed from the first frame: every corner hugs the
        // banner, the top edge drawn.
        assert_eq!(screen[(13, 8)].symbol(), "┌");
        assert_eq!(screen[(66, 8)].symbol(), "┐");
        assert_eq!(screen[(13, 14)].symbol(), "└");
        assert_eq!(screen[(66, 14)].symbol(), "┘");
        assert_eq!(screen[(16, 8)].symbol(), "─");
        // And the sweep painted it — pos 3 at phase 1 lands on the
        // ramp's first step.
        assert_eq!(screen[(16, 8)].style().fg, Some(RAMP[0]));
    }

    /// THE CLOCKWISE ROTATION, pinned cell-exact through the real
    /// tachyonfx effect: every frame repaints the same card, so the
    /// shift reads cell against cell — the color standing on a
    /// top-edge cell at one frame stands [`SPIN`] cells along the
    /// perimeter at the next (the sweep walks clockwise, [`SPIN`]
    /// cells per [`FRAME_STEP`]), and a band-boundary cell flips its
    /// ramp step in the same breath (one full ramp stretched around
    /// the card's perimeter).
    #[test]
    fn the_gradient_spins_clockwise_three_cells_per_frame() {
        let mut splash = Splash::new();
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("the terminal");
        // Two frames — the card never moves; only the sweep advances
        // (phases 1 and 2).
        terminal
            .draw(|frame| splash.paint(frame))
            .expect("the first frame");
        let one = terminal.backend().buffer().clone();
        terminal
            .draw(|frame| splash.paint(frame))
            .expect("the next frame");
        let two = terminal.backend().buffer();

        // The card's top edge: pos numbers the perimeter from the
        // card's top-left corner (13, 8).
        assert_eq!(one[(16, 8)].symbol(), "─", "the top edge drawn");
        // The spin, pinned by value: three cells along per frame.
        assert_eq!(
            one[(16, 8)].style().fg,
            two[(19, 8)].style().fg,
            "the color moved three cells clockwise along the top edge"
        );
        // And the sweep is a real sweep: pos 25 sits on a band
        // boundary (the 118-cell perimeter splits into six bands) —
        // its step flips between the two frames.
        assert_ne!(
            one[(38, 8)].style().fg,
            two[(38, 8)].style().fg,
            "the same cell changed step — the sweep moved"
        );
    }

    /// The tests' boot future: any payload, the stage's own error —
    /// pinned, so the stage may retire it mid-loop.
    type Boot = std::pin::Pin<Box<dyn Future<Output = Result<u8, tui::Error>>>>;

    /// THE DISMISSAL LAW, both gates: the truth alone does not
    /// dismiss (the splash holds its dwell), and the dwell alone does
    /// not dismiss (a slow boot keeps the splash walking). With the
    /// truth landing instantly, the stage returns at exactly the
    /// dwell — eleven frames for a 1200ms dwell on the 120ms beat.
    #[tokio::test(start_paused = true)]
    async fn the_stage_holds_the_full_dwell_even_when_the_truth_is_early() {
        let (mut terminal, draws) = counting_terminal();
        let mut boot: Option<Boot> = Some(Box::pin(async { Ok(7) }));
        let started = tokio::time::Instant::now();
        let truth = stage(&mut terminal, &mut boot)
            .await
            .expect("the stage dismisses");
        assert_eq!(truth, 7);
        assert_eq!(
            started.elapsed(),
            DWELL,
            "the dwell held in full — the truth did not rush the splash"
        );
        // Frame 0 + one per beat: 1 + 1200/120.
        assert_eq!(draws.get(), 11, "one frame per beat, no free-running tick");
    }

    /// A SLOW BOOT: the dwell passes with the truth still walking —
    /// the splash keeps animating (the frames keep firing) until the
    /// truth lands, however late, and only then dismisses.
    #[tokio::test(start_paused = true)]
    async fn a_slow_boot_keeps_the_splash_walking_past_the_dwell() {
        let (mut terminal, draws) = counting_terminal();
        let mut boot: Option<Boot> = Some(Box::pin(async {
            tokio::time::sleep(Duration::from_millis(2_000)).await;
            Ok(3)
        }));
        let started = tokio::time::Instant::now();
        let truth = stage(&mut terminal, &mut boot)
            .await
            .expect("the stage dismisses");
        assert_eq!(truth, 3);
        assert_eq!(
            started.elapsed(),
            Duration::from_millis(2_000),
            "the splash walked until the truth landed"
        );
        assert!(draws.get() > 11, "the frames kept firing past the dwell");
    }

    /// THE FAILURE GATE: a dead daemon yields the splash at once —
    /// well before the dwell — and the first paint still happened
    /// (the splash was up, never masking, never blank).
    #[tokio::test(start_paused = true)]
    async fn a_connect_failure_yields_the_splash_at_once() {
        let (mut terminal, draws) = counting_terminal();
        let mut boot: Option<Boot> = Some(Box::pin(async {
            tokio::time::sleep(Duration::from_millis(50)).await;
            Err(tui::IoSnafu {
                action: "the boot refused",
            }
            .into_error(io_error()))
        }));
        let started = tokio::time::Instant::now();
        let outcome = stage(&mut terminal, &mut boot).await;
        assert!(outcome.is_err(), "the failure rode through");
        assert!(
            started.elapsed() < DWELL,
            "the splash yielded before the dwell elapsed"
        );
        assert!(draws.get() >= 1, "the first paint stood before the failure");
    }

    /// THE FIRST-PAINT BOUND: with the boot never landing, the stage
    /// still paints — the art is on the glass while the daemon is
    /// being asked, not after. The timeout only ends the loop; the
    /// draw count proves the paint came first.
    #[tokio::test(start_paused = true)]
    async fn the_splash_paints_while_the_boot_is_still_walking() {
        let (mut terminal, draws) = counting_terminal();
        let mut boot: Option<Boot> = Some(Box::pin(std::future::pending()));
        let walk = stage(&mut terminal, &mut boot);
        tokio::time::timeout(Duration::from_secs(10), walk)
            .await
            .expect_err("a pending boot never dismisses");
        assert!(draws.get() > 1, "the frames painted while the boot walked");
    }
}
