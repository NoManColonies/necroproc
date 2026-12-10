//! The boot splash — the window's FIRST PAINT, and the boot stage's
//! whole face. One splash per session: the title `necroproc` in big
//! ASCII art ([`ART`], a hardcoded const, sculpted once to the
//! 80-column floor), its fit-content border card — one cell of air
//! hugging the banner — FLOATING centered on the screen, wearing a
//! PURPLE gradient that rotates CLOCKWISE around it for the whole
//! dwell. The texture is CLUSTERED and PING-PONG, not one ramp
//! stretched around the ring: [`CLIMB`] cells climb dark→bright
//! through the ramp's continuous spectrum, the bright value drags
//! [`DRAG`] more cells, and the climb's mirror glides back down to
//! the shade it started on — and the pattern tiles the ring a WHOLE
//! number of times, each repeat dilated by the perimeter's surplus,
//! so even the wrap lands shade on shade. The sweep advances
//! [`SPIN`] cells a beat, the bright head falling clockwise from
//! the card's top-left. The card stands BOLD
//! and THICK: heavy box glyphs, art and border alike bold, the sweep
//! only recoloring them — and the WHOLE SCREEN behind it washes in
//! [`theme::PAGE`], a dark purple-grey, the splash a lit card on a dark
//! field. Two rows below the card, centered, the boot line: the
//! session's own throbber (the crate's rule — the face rolled once
//! per walk, one pulse per [`throb::STEP`]) and the plain truth,
//! `Making local development awesome again...`. Two rows above the
//! card, centered, the
//! subtitle: `The terminal process manager` — the splash's word in
//! the ordinary tongue.
//!
//! The engine: `tachyonfx` carries the whole animation — a custom
//! [`fx::effect_fn_buf`] (the exabind idiom: the effect owns the
//! phase, the closure walks the perimeter, one `process` per frame).
//! The card's geometry is plain widgetry — the border never moves;
//! the gradient is the entire show. The carousel beat discipline
//! speaks: one stored deadline per frame ([`FRAME_STEP`], the
//! splash's own beat, slightly quicker than the dialogs'), no
//! free-running tick, the frames stop the moment the splash retires.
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
use ratatui::layout::Alignment;
use ratatui::layout::Rect;
use ratatui::style::Color;
use ratatui::style::Style;
use ratatui::text::Line;
use ratatui::text::Span;
use ratatui::widgets::Block;
use ratatui::widgets::BorderType;
use ratatui::widgets::Borders;
use ratatui::widgets::Paragraph;
use snafu::ResultExt;
use tachyonfx::Duration as FxDuration;
use tachyonfx::Effect;
use tachyonfx::fx;

use crate::cli::glyphs::Glyphs;
use crate::cli::glyphs::Spinner;
use crate::cli::throb;
use crate::error::tui;

use super::theme::PAGE;
use super::theme::RAMP;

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

/// THE DWELL: how long the splash stays once the truth has landed —
/// the plan's "a second or two", one constant. The `NECROPROC_SPLASH_DWELL`
/// env var (milliseconds) rides over it — the demo tapes' knob, a
/// longer stay for the recording; a production boot never sets the
/// var and keeps the constant. The dismissal gate is dwell AND truth:
/// a fast daemon still waits out the dwell (the art earns its
/// moment), a slow daemon keeps the splash walking (the frames keep
/// animating past [`DWELL`] until the truth lands).
const DWELL: Duration = Duration::from_millis(1200);

/// The dwell from the env's raw value: parseable milliseconds win
/// over [`DWELL`]; absent, empty, or unparseable falls back to the
/// constant — a typoed var never stretches the boot.
fn dwell_from(raw: Option<&str>) -> Duration {
    raw.and_then(|value| value.parse::<u64>().ok())
        .map(Duration::from_millis)
        .unwrap_or(DWELL)
}

/// The splash's frame cadence — its own beat, slightly faster than
/// the window's dialogs (the throbber's 120ms [`STEP`]): a boot
/// flourish moves quicker than a working indicator. Divides
/// [`DWELL`] evenly, so the dismissal lands on the dwell to the
/// millisecond.
///
/// [`STEP`]: crate::tui::progress::THROB_STEP
const FRAME_STEP: Duration = Duration::from_millis(100);

/// The sweep's speed — perimeter cells per beat. One cell a beat
/// crawled; three reads as a living gleam without whirling.
const SPIN: usize = 3;

/// The sweep's texture, CLUSTERED and PING-PONG — not one full ramp
/// stretched around the perimeter, and no hard cutoff anywhere. A
/// cycle at its natural size: this many cells climb dark→bright
/// (one twentieth of the spectrum a step, a quarter up, nearly to
/// the top), then [`DRAG`] more cells drag the bright value, then
/// the climb's mirror glides bright→dark back down to the very
/// shade the cycle started on.
const CLIMB: usize = 15;

/// The drag — the climb's top value held this many more cells, the
/// bright head's tail before the mirrored descent.
const DRAG: usize = 5;

/// One cycle's natural length — the forward stroke (climb, drag)
/// plus the backward stroke (the climb mirrored). The pattern's
/// period BEFORE the stretch: the ring tiles it a whole number of
/// times, each repeat dilated by the perimeter's surplus, so the
/// pattern never runs out mid-stroke and the wrap lands shade on
/// shade.
const CYCLE: usize = CLIMB + DRAG + CLIMB;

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

/// The ramp's continuous spectrum — `v` from 0 (the ramp's dark
/// end) to 1 (its bright end), adjacent ramp anchors blended where
/// `v` falls between them. The clustered sweep reads sub-ramp steps
/// (one twentieth of the spectrum a cell), so the walk needs shades
/// between the const's six colors.
fn spectrum(v: f32) -> Color {
    let c = (1.0 - v.clamp(0.0, 1.0)) * (RAMP.len() - 1) as f32;
    let at = c as usize;
    let frac = c - at as f32;
    if at + 1 >= RAMP.len() {
        RAMP[at]
    } else {
        blend(RAMP[at], RAMP[at + 1], frac)
    }
}

/// Two [`Color::Rgb`] anchors lerped — `t` 0 the first, 1 the
/// second, each channel rounded. Non-Rgb anchors (never ours) fall
/// to the nearer end.
fn blend(a: Color, b: Color, t: f32) -> Color {
    let (Color::Rgb(ar, ag, ab), Color::Rgb(br, bg, bb)) = (a, b) else {
        return if t < 0.5 { a } else { b };
    };
    let mix = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t).round() as u8;
    Color::Rgb(mix(ar, br), mix(ag, bg), mix(ab, bb))
}

/// The clockwise perimeter gradient — the tachyonfx effect. The
/// effect owns the phase (one notch per `process`); the closure walks
/// the ring's perimeter clockwise from the top-left corner — top
/// left→right, right top→bottom, bottom right→left, left bottom→top
/// — and paints each cell its shade of [`CYCLE`], the clustered
/// texture tiled around the border (read through [`spectrum`], the
/// ramp's continuous blend). The phase SUBTRACTS from the perimeter
/// position, so each frame's pattern sits [`SPIN`] cells further
/// along the walk than the last — the bright head crawls clockwise,
/// around and around, for the whole dwell.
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
        // The dynamic fill: how many WHOLE cycles the ring holds,
        // and the pattern's stretched total. The perimeter's
        // surplus over those natural cycles dilates every pattern
        // unit by the same fraction, so the tiles end exactly where
        // the ring does.
        let repeats = (len / CYCLE).max(1);
        let total = CYCLE * repeats;
        let mut paint = |pos: usize, x: u16, y: u16| {
            if let Some(cell) = buf.cell_mut((x, y)) {
                // The clockwise walk: the shift moves the pattern
                // toward higher perimeter positions.
                let at = (pos + len - shift % len) % len;
                // The clustered ping-pong, stretched to fit: the
                // position scales onto the pattern's whole tiles (a
                // 30-pattern in a 100-ring repeats three times, the
                // ten spare cells spread a third of a shade extra
                // per repeat), then reads the forward stroke — a
                // quarter of the spectrum up, one twentieth a step,
                // the top value dragging [`DRAG`] cells — and the
                // climb mirrored, gliding back down to the stroke's
                // own first shade. No cycle runs out mid-stroke; no
                // cycle hands to the next with a snap.
                let k = (at * total / len) % CYCLE;
                let forward = CLIMB + DRAG;
                let j = if k < forward { k } else { CYCLE - 1 - k };
                let v = (5 + j).min(4 + CLIMB) as f32 / 20.0;
                cell.set_fg(spectrum(v));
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
    face: &'static Spinner,
}

impl Splash {
    /// The splash from the session's palette: the ring wound fresh,
    /// and — the dialog's own rule — the throbber's face rolled ONCE
    /// per walk, so a session breathes as one organism.
    fn new(glyphs: &'static Glyphs) -> Self {
        Self {
            tick: 0,
            ring: gradient(),
            face: throb::roll(glyphs.spinners),
        }
    }

    /// One frame, and every frame the same card: the art first —
    /// always, the payload — then its hugging border, then the
    /// rotating sweep, then the boot line under it all. The card
    /// stands BOLD (art and border both — the distinction the user
    /// asked for), and the sweep only ever sets fg, so the bold
    /// rides every frame through it. The gradient's `process` rides
    /// [`FRAME_STEP`]: one notch per frame, the beat discipline's
    /// arithmetic.
    fn paint(&mut self, frame: &mut Frame) {
        let area = frame.area();
        let card = card_rect(area);
        // The backdrop first — the whole screen washed dark. Every
        // later layer keeps this background (none of them sets one:
        // the art spans carry fg only, the border style fg only,
        // the sweep sets fg only), so the fill shows through
        // everywhere — the card a lit object on its dark field.
        frame.render_widget(Block::default().style(Style::new().bg(PAGE)), area);
        let art: Vec<Line<'static>> = ART
            .lines()
            .map(|row| Line::from(Span::styled(row, Style::new().fg(RAMP[0]).bold())))
            .collect();
        frame.render_widget(Paragraph::new(art), art_rect(area));
        frame.render_widget(
            Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Thick)
                .border_style(Style::new().bold()),
            card_rect(area),
        );
        let step = FxDuration::from_millis(FRAME_STEP.as_millis() as u32);
        self.ring.process(step, frame.buffer_mut(), card);
        // The boot line — two rows below the card, centered: the
        // session's own throbber walking the crate's rule (the face
        // rolled once at construction; one pulse per the shared
        // [`throb::STEP`], derived from elapsed time, so the crate's
        // beat holds however fast the splash's own frames run) and
        // the plain truth of what the splash is doing beside it.
        // Every face colors its glyph CYAN while it turns (the
        // unification law — the dialog's own crossing).
        let pulses = usize::from(self.tick) * FRAME_STEP.as_millis() as usize
            / throb::STEP.as_millis() as usize;
        let glyph = throb::glyph(self.face.glyphs, pulses);
        let mut spans = Vec::with_capacity(2);
        match self.face.color(pulses) {
            Some(color) => spans.push(Span::styled(
                glyph.to_string(),
                Style::new().fg(super::progress::glass_color(color)),
            )),
            None => spans.push(Span::raw(glyph.to_string())),
        }
        spans.push(Span::raw(" Making local development awesome again..."));
        frame.render_widget(
            Paragraph::new(Line::from(spans)).alignment(Alignment::Center),
            Rect {
                x: area.x,
                y: card.bottom() + 1,
                width: area.width,
                height: 1,
            },
        );
        // The subtitle — two rows ABOVE the card, centered: the
        // mirror of the boot line, the splash's word in the ordinary
        // tongue, riding bare like the truth below.
        frame.render_widget(
            Paragraph::new(Line::from("The terminal process manager")).alignment(Alignment::Center),
            Rect {
                x: area.x,
                y: card.y.saturating_sub(2),
                width: area.width,
                height: 1,
            },
        );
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
    glyphs: &'static Glyphs,
) -> Result<T, tui::Error>
where
    B: Backend<Error = std::io::Error>,
    F: Future<Output = Result<T, tui::Error>> + Unpin,
{
    let mut splash = Splash::new(glyphs);
    // The dwell: the constant, or the env knob riding over it.
    let dwell = dwell_from(std::env::var("NECROPROC_SPLASH_DWELL").ok().as_deref());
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
        if started.elapsed() >= dwell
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

    use crate::cli::glyphs::Glyphs;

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
        let mut splash = Splash::new(&Glyphs::ASCII);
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
        // The banner wears the ramp's bright head — and stands bold.
        assert_eq!(screen[(x, y)].style().fg, Some(RAMP[0]));
        assert!(
            screen[(x, y)]
                .style()
                .add_modifier
                .contains(ratatui::style::Modifier::BOLD),
            "the art bold"
        );
        // The backdrop fills the WHOLE screen — bare corner, the
        // card's air, and the swept border alike (every layer above
        // it sets fg only, so the fill shows through everywhere).
        assert_eq!(screen[(0, 0)].style().bg, Some(PAGE));
        assert_eq!(screen[(x, y)].style().bg, Some(PAGE));
        assert_eq!(screen[(16, 8)].style().bg, Some(PAGE));
        // The card framed from the first frame: every corner hugs the
        // banner, the thick top edge drawn — bold too.
        assert_eq!(screen[(13, 8)].symbol(), "┏");
        assert_eq!(screen[(66, 8)].symbol(), "┓");
        assert_eq!(screen[(13, 14)].symbol(), "┗");
        assert_eq!(screen[(66, 14)].symbol(), "┛");
        assert_eq!(screen[(16, 8)].symbol(), "━");
        assert!(
            screen[(16, 8)]
                .style()
                .add_modifier
                .contains(ratatui::style::Modifier::BOLD),
            "the border bold"
        );
        // And the sweep painted it — pos 3 at phase 1 sits at cycle
        // cell 0 (the shift cancels it): the climb's first shade, a
        // quarter of the spectrum up.
        assert_eq!(screen[(16, 8)].style().fg, Some(spectrum(0.25)));
    }

    /// THE CLOCKWISE ROTATION, pinned cell-exact through the real
    /// tachyonfx effect: every frame repaints the same card, so the
    /// shift reads cell against cell — the color standing on a
    /// top-edge cell at one frame stands [`SPIN`] cells along the
    /// perimeter at the next (the sweep walks clockwise, [`SPIN`]
    /// cells per [`FRAME_STEP`]), and a cycle-seam cell flips its
    /// shade in the same breath (the bright drag giving way to the
    /// mirrored descent as the ping-pong advances).
    #[test]
    fn the_gradient_spins_clockwise_three_cells_per_frame() {
        let mut splash = Splash::new(&Glyphs::ASCII);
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
        assert_eq!(one[(16, 8)].symbol(), "━", "the thick top edge drawn");
        // The spin, pinned by value: three cells along per frame.
        assert_eq!(
            one[(16, 8)].style().fg,
            two[(19, 8)].style().fg,
            "the color moved three cells clockwise along the top edge"
        );
        // And the sweep is a real sweep: x = 40 reads the mirrored
        // descent on frame 1 (0.90), the bright drag on frame 2
        // (0.95) — its shade flips between the two frames.
        assert_ne!(
            one[(40, 8)].style().fg,
            two[(40, 8)].style().fg,
            "the same cell changed step — the sweep moved"
        );
    }

    /// THE PING-PONG TEXTURE, pinned cell-exact: the perimeter is
    /// not one full ramp stretched around it, and no cycle hands to
    /// the next with a snap. The pattern tiles the ring a WHOLE
    /// number of times — three 35-cell cycles fill the 118-cell
    /// perimeter, dilated by the thirteen spare cells (a fraction
    /// of a shade per pattern unit, some shades taking two cells) —
    /// so the wrap lands the descent's last shade on the climb's
    /// first, their shared dark. On the card's top edge (shift 3,
    /// phase 1) pattern unit 0 falls at x = 16.
    #[test]
    fn the_sweep_is_a_ping_pong_climb_with_a_dragging_bright_head() {
        let mut splash = Splash::new(&Glyphs::ASCII);
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("the terminal");
        terminal
            .draw(|frame| splash.paint(frame))
            .expect("the first frame");
        let screen = terminal.backend().buffer();

        // The climb is REAL: distinct rising shades — with the
        // stretch's own signature, the first shade spanning two
        // cells (the dilation's gentlest step).
        assert_eq!(screen[(16, 8)].style().fg, Some(spectrum(0.25)));
        assert_eq!(screen[(17, 8)].style().fg, Some(spectrum(0.25)));
        assert_eq!(screen[(18, 8)].style().fg, Some(spectrum(0.30)));
        assert_eq!(screen[(19, 8)].style().fg, Some(spectrum(0.35)));
        assert_ne!(screen[(18, 8)].style().fg, screen[(19, 8)].style().fg);

        // The bright head DRAGS: the climb's top, the drag, and the
        // turnaround — dilated — hold the near-bright across eight
        // perimeter cells.
        for x in 32..=39 {
            assert_eq!(screen[(x, 8)].symbol(), "━", "the top edge at {x}");
            assert_eq!(
                screen[(x, 8)].style().fg,
                Some(spectrum(0.95)),
                "the bright head holds at {x}"
            );
            assert!(
                screen[(x, 8)]
                    .style()
                    .add_modifier
                    .contains(ratatui::style::Modifier::BOLD),
                "bold rides the sweep at {x}"
            );
        }

        // And the stroke TURNS, not snaps: the cells after the
        // bright head begin the mirrored descent, one shade a step.
        assert_eq!(screen[(40, 8)].style().fg, Some(spectrum(0.90)));
        assert_eq!(screen[(41, 8)].style().fg, Some(spectrum(0.85)));

        // THE SEAM — the ring's wrap, sitting right here on the top
        // edge: the descent's last step (x = 14) lands on the bottom
        // shade (x = 15) and the next cycle's climb starts on that
        // same dark (x = 16) — no cutoff anywhere.
        assert_eq!(screen[(14, 8)].style().fg, Some(spectrum(0.30)));
        assert_eq!(screen[(15, 8)].style().fg, Some(spectrum(0.25)));
        assert_eq!(
            screen[(15, 8)].style().fg,
            screen[(16, 8)].style().fg,
            "the strokes meet on their shared dark shade"
        );

        // And the pattern REPEATS: the second cycle's climb starts
        // forty cells along — the same dark, rising again.
        assert_eq!(screen[(56, 8)].style().fg, Some(spectrum(0.25)));
        assert_eq!(screen[(57, 8)].style().fg, Some(spectrum(0.30)));
        assert_eq!(screen[(58, 8)].style().fg, Some(spectrum(0.35)));
    }

    /// THE BOOT LINE: two rows below the card, centered — the
    /// session's own throbber walking the crate's rule and the plain
    /// truth beside it. The throb turns on the SHARED
    /// [`throb::STEP`], not the splash's own faster frames: 100ms
    /// beats collect into 120ms pulses, so the first frame and the
    /// first beat show the same glyph and only the third frame
    /// (200ms, one full pulse) turns the cycle.
    #[test]
    fn the_boot_line_centers_under_the_card_and_throbs_on_the_crate_beat() {
        let mut splash = Splash::new(&Glyphs::ASCII);
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("the terminal");
        terminal.draw(|frame| splash.paint(frame)).expect("frame 0");
        let screen = terminal.backend().buffer();

        // The line lives at row 16 — two below the card's bottom
        // edge (row 14) — and centers: the ASCII face's glyph, one
        // space, and the truth are 43 cells; ratatui's centered line
        // puts the odd slack on the LEFT, so x starts at 19.
        assert_eq!(screen[(18, 16)].symbol(), " ", "the left padding");
        assert_eq!(screen[(19, 16)].symbol(), "-", "the throb's first glyph");
        assert_eq!(screen[(20, 16)].symbol(), " ", "the separator");
        let mut text = String::new();
        for x in 21..62 {
            text.push(screen[(x, 16)].symbol().chars().next().unwrap_or(' '));
        }
        assert_eq!(text, "Making local development awesome again...");
        assert_eq!(screen[(62, 16)].symbol(), " ", "the right padding");
        // The truth rides bare — the terminal's default fg (Reset),
        // never a themed color: only the glyph would carry one.
        assert_eq!(screen[(21, 16)].style().fg, Some(Color::Reset));

        // THE CRATE'S BEAT: one splash frame later (100ms) the throb
        // has not turned — 100ms is not yet a pulse.
        splash.tick = 1;
        terminal.draw(|frame| splash.paint(frame)).expect("frame 1");
        let screen = terminal.backend().buffer();
        assert_eq!(screen[(19, 16)].symbol(), "-", "no pulse yet");

        // Two frames (200ms): one full pulse — the cycle turns.
        splash.tick = 2;
        terminal.draw(|frame| splash.paint(frame)).expect("frame 2");
        let screen = terminal.backend().buffer();
        assert_eq!(
            screen[(19, 16)].symbol(),
            "\\",
            "one pulse — the cycle turned"
        );
    }

    /// THE DWELL KNOB: `NECROPROC_SPLASH_DWELL` rides over the
    /// constant only when it parses as milliseconds — absent, empty,
    /// or garbage falls back, so a typoed var never stretches a
    /// production boot.
    #[test]
    fn the_dwell_knob_wins_only_when_parseable() {
        assert_eq!(dwell_from(None), DWELL, "absent is the constant");
        assert_eq!(dwell_from(Some("")), DWELL, "empty is the constant");
        assert_eq!(dwell_from(Some("soon")), DWELL, "garbage is the constant");
        assert_eq!(
            dwell_from(Some("4000")),
            Duration::from_millis(4000),
            "parseable milliseconds ride over"
        );
    }

    /// The tests' boot future: any payload, the stage's own error —
    /// pinned, so the stage may retire it mid-loop.
    type Boot = std::pin::Pin<Box<dyn Future<Output = Result<u8, tui::Error>>>>;

    /// THE SUBTITLE: two rows ABOVE the card, centered — the mirror
    /// of the boot line, the splash's word in the ordinary tongue.
    #[test]
    fn the_subtitle_sits_above_the_card_and_centers() {
        let mut splash = Splash::new(&Glyphs::ASCII);
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("the terminal");
        terminal.draw(|frame| splash.paint(frame)).expect("frame 0");
        let screen = terminal.backend().buffer();

        // The line lives at row 6 — two above the card's top edge
        // (row 8) — and centers: 28 cells, even slack, so x starts
        // at 26.
        assert_eq!(screen[(25, 6)].symbol(), " ", "the left padding");
        let mut text = String::new();
        for x in 26..54 {
            text.push(screen[(x, 6)].symbol().chars().next().unwrap_or(' '));
        }
        assert_eq!(text, "The terminal process manager");
        assert_eq!(screen[(54, 6)].symbol(), " ", "the right padding");
        // Bare — the terminal's default fg, like the truth below.
        assert_eq!(screen[(26, 6)].style().fg, Some(Color::Reset));
        // And the row between is air — the card's top edge stands at
        // row 8, untouched.
        assert_eq!(screen[(40, 7)].symbol(), " ");
        assert_eq!(screen[(13, 8)].symbol(), "┏");
    }
    /// THE DISMISSAL LAW, both gates: the truth alone does not
    /// dismiss (the splash holds its dwell), and the dwell alone does
    /// not dismiss (a slow boot keeps the splash walking). With the
    /// truth landing instantly, the stage returns at exactly the
    /// dwell — thirteen frames for a 1200ms dwell on the 100ms beat.
    #[tokio::test(start_paused = true)]
    async fn the_stage_holds_the_full_dwell_even_when_the_truth_is_early() {
        let (mut terminal, draws) = counting_terminal();
        let mut boot: Option<Boot> = Some(Box::pin(async { Ok(7) }));
        let started = tokio::time::Instant::now();
        let truth = stage(&mut terminal, &mut boot, &Glyphs::ASCII)
            .await
            .expect("the stage dismisses");
        assert_eq!(truth, 7);
        assert_eq!(
            started.elapsed(),
            DWELL,
            "the dwell held in full — the truth did not rush the splash"
        );
        // Frame 0 + one per beat: 1 + 1200/100.
        assert_eq!(draws.get(), 13, "one frame per beat, no free-running tick");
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
        let truth = stage(&mut terminal, &mut boot, &Glyphs::ASCII)
            .await
            .expect("the stage dismisses");
        assert_eq!(truth, 3);
        assert_eq!(
            started.elapsed(),
            Duration::from_millis(2_000),
            "the splash walked until the truth landed"
        );
        assert!(draws.get() > 13, "the frames kept firing past the dwell");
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
        let outcome = stage(&mut terminal, &mut boot, &Glyphs::ASCII).await;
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
        let walk = stage(&mut terminal, &mut boot, &Glyphs::ASCII);
        tokio::time::timeout(Duration::from_secs(10), walk)
            .await
            .expect_err("a pending boot never dismisses");
        assert!(draws.get() > 1, "the frames painted while the boot walked");
    }
}
