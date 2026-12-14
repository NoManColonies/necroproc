//! The palette: the one home for every color the interface speaks.
//! Two laws live here. THE ROLE LAW: nothing outside this module
//! names a raw color — consumers speak the roles (the page's wash, a
//! panel's floor, the alive green) and this module alone decides what
//! each role looks like; a re-theme revises one file. The passthrough
//! converters are the one exception, and they are not the interface's
//! voice: the progress glass maps the CHILD's ANSI output cell by
//! cell (what the pane shows is the process's own truth) and the
//! freeze hardcopy writes SGR for the same reason — translation, not
//! taste.
//!
//! THE SURFACES: the whole page washes in [`PAGE`] — the splash's
//! backdrop, re-homed, the dark purple-grey the bare boot word
//! stands on — and every section that renders its own floor recesses onto
//! [`PANEL`], one shade darker, so the page reads as a field and the
//! panels as objects on it: the monitor's output pane, the
//! dashboard's two halves (the rows striped by [`PANEL_STRIPE`], the
//! selected row carrying the gutter's yellow caret — no lit floor of
//! its own), the floating dialog glasses.
//! The shades are one family — purple-leaning greys, kin to the ramp
//! — ordered panel < stripe < page so the distinction never inverts.
//!
//! The accents ride the terminal's ANSI palette by choice: the
//! interface's fg voices agree with the child pane's own ANSI colors,
//! so a terminal theme that remaps its sixteen colors moves both
//! together.

use ratatui::style::Color;

/// The whole page's wash — the splash's backdrop (Dracula's own
/// background, kin to the ramp's purple): every frame's first paint,
/// the chrome standing fg-only on it, the panels recessing off it.
pub(crate) const PAGE: Color = Color::Rgb(0x28, 0x2a, 0x36);

/// The sections' floor — one shade darker than the page, so a panel
/// reads as recessed, distinct: the monitor's output pane, the
/// dashboard's halves, the dialog glasses.
pub(crate) const PANEL: Color = Color::Rgb(0x21, 0x22, 0x2c);

/// The tree's even rows — one breath above the panel floor: the
/// stripe the dashboard's rows alternate (odd rows ride the floor).
pub(crate) const PANEL_STRIPE: Color = Color::Rgb(0x26, 0x28, 0x37);

/// The purple ramp, bright falling to dark — one const, the chrome's
/// gradient vocabulary (the boot logo shades through its own three
/// ramps below, not this one). The third step is Dracula's purple —
/// the brand voice.
pub(crate) const RAMP: [Color; 6] = [
    Color::Rgb(0xf5, 0xed, 0xff),
    Color::Rgb(0xd9, 0xb8, 0xff),
    Color::Rgb(0xbd, 0x93, 0xf9),
    Color::Rgb(0x8f, 0x5f, 0xe8),
    Color::Rgb(0x6a, 0x3f, 0xc0),
    Color::Rgb(0x47, 0x2a, 0x85),
];

/// THE LOGO RAMPS — the boot splash's three words, each shading
/// through its own fixed ramp between two endpoint consts. The grain
/// draws every ramp's two extreme shades; the rows own the middle
/// steps. The Role Law holds: the endpoints live here, and the splash
/// names these shade roles, never a raw color.
const NECRO_LIGHT: Color = RAMP[1];
/// The slate deep end — the reference's deepest ink, kin to
/// [`DIM_TEXT`].
const NECRO_DEEP: Color = Color::Rgb(0x4b, 0x5a, 0x8c);
/// The bone highlight — Dracula's white warmed a tenth toward its
/// orange.
const SKULL_LIGHT: Color = Color::Rgb(0xf9, 0xf2, 0xe5);
/// The aged bone — warm tan dirt.
const SKULL_DEEP: Color = Color::Rgb(0xa3, 0x92, 0x6f);
/// The `proc` grey, the light end.
const PROC_LIGHT: Color = Color::Rgb(0xc8, 0xcb, 0xd4);
/// The `proc` grey, the deep end.
const PROC_DEEP: Color = Color::Rgb(0x56, 0x5b, 0x6b);

/// One ramp step: shade `k` of `n` between the ends `a` and `b`, per
/// channel `(2·(a·(n-1-k) + b·k) + (n-1)) / (2·(n-1))` — integer,
/// round-half-up, no floats anywhere near the palette.
fn lerp(a: Color, b: Color, n: usize, k: usize) -> Color {
    let (Color::Rgb(ar, ag, ab), Color::Rgb(br, bg, bb)) = (a, b) else {
        unreachable!("the logo ramps are rgb consts");
    };
    let d = n - 1;
    let mix = |x: u8, y: u8| {
        let num = 2 * (u16::from(x) * (d - k) as u16 + u16::from(y) * k as u16) + d as u16;
        (num / (2 * d) as u16) as u8
    };
    Color::Rgb(mix(ar, br), mix(ag, bg), mix(ab, bb))
}

/// The `necro` word's shade at `level` — seven levels, `0` the light
/// end and `6` the deep: rows 1–5 own levels `1..=5`, the two
/// extremes the grain's alone.
pub(crate) fn necro_shade(level: usize) -> Color {
    lerp(NECRO_LIGHT, NECRO_DEEP, 7, level)
}

/// The skull's shade at `level` — six levels, `0` the light end and
/// `5` the deep: rows 1–4 own `1..=4`, the extremes the grain's.
pub(crate) fn skull_shade(level: usize) -> Color {
    lerp(SKULL_LIGHT, SKULL_DEEP, 6, level)
}

/// The `proc` word's shade at `level` — eight levels, `0` the light
/// end and `7` the deep: rows 0–5 own `1..=6` (the `p` descender's
/// rows clamp to the band's last), the extremes the grain's.
pub(crate) fn proc_shade(level: usize) -> Color {
    lerp(PROC_LIGHT, PROC_DEEP, 8, level)
}

/// The alive green — the state glyph and word, the horde's alive
/// bucket: a process that runs and answers.
pub(crate) const ALIVE: Color = Color::Green;

/// The working cyan — the `*-ing` states (summoning, rising,
/// retrying, restarting, preset swap) and the horde's in-progress
/// bucket: work in motion, not a result.
pub(crate) const WORKING: Color = Color::Cyan;

/// The degraded yellow — the degraded run and the deps-failed hold:
/// a human should look, but neither is the corpse's alarm.
pub(crate) const DEGRADED: Color = Color::Yellow;

/// The crashed red — the corpse's own voice, glyph and word agree.
pub(crate) const CRASHED: Color = Color::Red;

/// The warning yellow — a log line's WARN severity.
pub(crate) const WARN: Color = Color::Yellow;

/// The alarm red — a log line's ERROR severity (bold) and the
/// footer's refusal prose: the interface's loudest voice.
pub(crate) const ERROR: Color = Color::Red;

/// The key white — the hint template's key spans, the action beside
/// each receding dim.
pub(crate) const KEY: Color = Color::White;

/// The pin blue — the palette's thumbtack, in the CLI pin
/// vocabulary's blue: the pinned fact rides the name wherever it
/// speaks.
pub(crate) const PIN: Color = Color::Blue;

/// The caret yellow — the modal lists' cursor mark, the operator's
/// ruling in the gutter.
pub(crate) const CARET: Color = Color::Yellow;

/// The dim voice — Dracula's comment grey, kin to the page's own
/// background family: the one color the whole page recedes to under
/// a dialog, every fg/bg the field spoke giving way to it (the
/// the dialog's dimmed field rides it over the page's wash —
/// [`crate::tui::modal::glass::dim_field`]).
pub(crate) const DIM_TEXT: Color = Color::Rgb(0x62, 0x72, 0xa4);

/// The brand voice — Dracula's purple, the ramp's third step (the
/// palette names no literal primary; the purple IS the brand): the
/// window's corner blocks' background, the page's own wash their fg,
/// so a block reads as the theme's inversion.
pub(crate) const BRAND: Color = RAMP[2];

/// The corner block: the brand voice as a unit — the text wrapped in
/// one cell of padding each side, every cell `bg` the brand's purple,
/// `fg` the page's wash, the letters BOLD — the identity read at a
/// glance. One helper, both corners (the logo
/// leading the tab strip, the version trailing the footer);
/// identity chrome — no click targets, no sink rows.
pub(crate) fn brand_block(text: &str) -> ratatui::text::Span<'static> {
    ratatui::text::Span::styled(
        format!(" {text} "),
        ratatui::style::Style::new()
            .bg(BRAND)
            .fg(PAGE)
            .add_modifier(ratatui::style::Modifier::BOLD),
    )
}

/// The version corner's block: ` v{version} ` — the mismatch
/// checker's own fact, read at build.
pub(crate) fn version_block() -> ratatui::text::Span<'static> {
    brand_block(concat!("v", env!("CARGO_PKG_VERSION")))
}

#[cfg(test)]
mod tests {
    use super::BRAND;
    use super::PAGE;
    use super::PANEL;
    use super::PANEL_STRIPE;
    use super::RAMP;

    /// THE BLOCK'S UNIT LAW: one cell of padding each side, every
    /// cell wearing the inversion — `bg` the brand's purple, `fg`
    /// the page's wash, the letters BOLD — the logo and the version
    /// alike (one helper, both corners).
    #[test]
    fn the_brand_block_speaks_the_inversion() {
        let logo = super::brand_block("NECROPROC");
        assert_eq!(logo.content, " NECROPROC ", "one cell of padding a side");
        assert_eq!(logo.width(), 11, "the logo spends exactly its cells");
        assert_eq!(logo.style.bg, Some(BRAND), "the block's floor is the brand");
        assert_eq!(logo.style.fg, Some(PAGE), "the block's voice is the wash");
        assert!(
            logo.style
                .add_modifier
                .contains(ratatui::style::Modifier::BOLD),
            "the block's letters are bold"
        );

        let version = super::version_block();
        assert_eq!(
            version.content,
            concat!(" v", env!("CARGO_PKG_VERSION"), " "),
            "the version reads the build's own fact"
        );
        assert_eq!(version.style.bg, Some(BRAND), "both corners wear the brand");
        assert_eq!(version.style.fg, Some(PAGE), "both corners speak the wash");
        assert!(
            version
                .style
                .add_modifier
                .contains(ratatui::style::Modifier::BOLD),
            "both corners' letters are bold"
        );
    }

    /// A color's weight: the channel sum — crude, but the surface
    /// law below only needs ORDERING, and one family of purple
    /// greys orders the same by sum as by the eye.
    fn weight(color: ratatui::style::Color) -> u32 {
        match color {
            ratatui::style::Color::Rgb(r, g, b) => r as u32 + g as u32 + b as u32,
            other => panic!("the surfaces are rgb: {other:?}"),
        }
    }

    /// THE SURFACES' ORDER: the panel recesses BELOW the page, the
    /// stripe sits between floor and page — the distinction never
    /// inverts, every shade its own (the wash serves the panels, not
    /// a flat field).
    #[test]
    fn the_surfaces_order_panel_below_stripe_below_page() {
        assert!(weight(PANEL) < weight(PANEL_STRIPE), "the floor is lowest");
        assert!(
            weight(PANEL_STRIPE) < weight(PAGE),
            "the stripe stays under the page"
        );
        assert_ne!(PAGE, PANEL, "the page and the panel are distinct");
    }

    /// THE RAMP FALLS: six steps, each strictly darker than the last
    /// — the gradient's whole vocabulary is a descent, the head the
    /// brightest purple the chrome wears.
    #[test]
    fn the_ramp_falls_bright_to_dark() {
        assert_eq!(RAMP.len(), 6, "one const, six steps");
        for pair in RAMP.windows(2) {
            assert!(
                weight(pair[0]) > weight(pair[1]),
                "each step darker: {pair:?}"
            );
        }
    }

    /// THE LOGO RAMPS' SHADES: twenty-one exact colors, pinned —
    /// seven for `necro`, six for the skull, eight for `proc` — each
    /// ramp falling strictly darker step to step, the ends the consts
    /// they claim.
    #[test]
    fn the_logo_ramps_carry_their_exact_shades_and_each_falls() {
        use super::necro_shade;
        use super::proc_shade;
        use super::skull_shade;

        use ratatui::style::Color;

        let necro = [
            Color::Rgb(0xd9, 0xb8, 0xff),
            Color::Rgb(0xc1, 0xa8, 0xec),
            Color::Rgb(0xaa, 0x99, 0xd9),
            Color::Rgb(0x92, 0x89, 0xc6),
            Color::Rgb(0x7a, 0x79, 0xb2),
            Color::Rgb(0x63, 0x6a, 0x9f),
            Color::Rgb(0x4b, 0x5a, 0x8c),
        ];
        let skull = [
            Color::Rgb(0xf9, 0xf2, 0xe5),
            Color::Rgb(0xe8, 0xdf, 0xcd),
            Color::Rgb(0xd7, 0xcc, 0xb6),
            Color::Rgb(0xc5, 0xb8, 0x9e),
            Color::Rgb(0xb4, 0xa5, 0x87),
            Color::Rgb(0xa3, 0x92, 0x6f),
        ];
        let proc = [
            Color::Rgb(0xc8, 0xcb, 0xd4),
            Color::Rgb(0xb8, 0xbb, 0xc5),
            Color::Rgb(0xa7, 0xab, 0xb6),
            Color::Rgb(0x97, 0x9b, 0xa7),
            Color::Rgb(0x87, 0x8b, 0x98),
            Color::Rgb(0x77, 0x7b, 0x89),
            Color::Rgb(0x66, 0x6b, 0x7a),
            Color::Rgb(0x56, 0x5b, 0x6b),
        ];
        for (k, want) in necro.iter().enumerate() {
            assert_eq!(necro_shade(k), *want, "necro shade {k}");
        }
        for (k, want) in skull.iter().enumerate() {
            assert_eq!(skull_shade(k), *want, "skull shade {k}");
        }
        for (k, want) in proc.iter().enumerate() {
            assert_eq!(proc_shade(k), *want, "proc shade {k}");
        }
        for ramp in [&necro[..], &skull[..], &proc[..]] {
            for pair in ramp.windows(2) {
                assert!(
                    weight(pair[0]) > weight(pair[1]),
                    "each step darker: {pair:?}"
                );
            }
        }
    }
}
