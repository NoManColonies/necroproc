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
//! together. The ripple's backdrop twins sit beside them in RGB
//! ([`ALIVE_BACKDROP`] and kin — the accents' backdrop bodies,
//! Dracula's own): a backdrop cannot ride a remapped ANSI slot, so
//! the ripple's tints speak fixed RGB while the fg voices stay the
//! terminal's own.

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

/// The de-sync's magenta — Dracula's pink: the TV de-sync's magenta
/// filter tints the band's shades `9/16` toward it
/// ([`tint_toward`]), the tear's warm voice.
pub(crate) const DESYNC_MAGENTA: Color = Color::Rgb(0xff, 0x79, 0xc6);

/// The de-sync's cyan — Dracula's cyan: the tear's cold voice, the
/// tint's other const ([`tint_toward`]).
pub(crate) const DESYNC_CYAN: Color = Color::Rgb(0x8b, 0xe9, 0xfd);

/// The de-sync's tint: the shade `9/16` toward the tint — the
/// ramps' own integer lerp (seventeen levels, step nine:
/// round-half-up per channel, `(2·(a·7 + b·9) + 16) / 32`), so the
/// mix speaks the same arithmetic the ramps do and never a float.
pub(crate) fn tint_toward(shade: Color, tint: Color) -> Color {
    lerp(shade, tint, 17, 9)
}

/// The ripple's mix: shade `permille` of 1001 toward the tint — the
/// ramps' own integer lerp (round-half-up per channel), so the
/// ripple's grades speak the same arithmetic the palette speaks and
/// never a float. `permille` is thousandths, `0..=1000`; the ramp's
/// own fn stays `u16`-narrow for its seven-step ramps, so this one
/// speaks the same formula in `u32` (255·1000 outgrows a u16).
pub(crate) fn mix(base: Color, tint: Color, permille: u16) -> Color {
    let (Color::Rgb(ar, ag, ab), Color::Rgb(br, bg, bb)) = (base, tint) else {
        unreachable!("the ripple mixes rgb const pairs");
    };
    let k = u32::from(permille);
    let mix = |x: u8, y: u8| {
        let num = 2 * (u32::from(x) * (1000 - k) + u32::from(y) * k) + 1000;
        (num / 2000) as u8
    };
    Color::Rgb(mix(ar, br), mix(ag, bg), mix(ab, bb))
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

/// The ripple's backdrop twins — the accents' RGB bodies (Dracula's
/// own, the theme the page is cut from), the state families a row's
/// ripple tints toward ([`crate::tui::dashboard::ripple`]): alive
/// green; the five in-flight states the working cyan (Dracula's own
/// cyan — the de-sync's const's color, a second seat for a second
/// law); the degraded run and the deps-failed hold the warning
/// yellow; the corpse the crashed red. The dim family ripples toward
/// [`DIM_TEXT`] (a backdrop needs a colour, not a modifier). These
/// ride RGB by choice's price: a terminal that remaps its sixteen
/// colors moves the fg voices but not these, so the peak may sit a
/// hair off the glyph's own accent.
pub(crate) const ALIVE_BACKDROP: Color = Color::Rgb(0x50, 0xfa, 0x7b);
pub(crate) const WORKING_BACKDROP: Color = Color::Rgb(0x8b, 0xe9, 0xfd);
pub(crate) const DEGRADED_BACKDROP: Color = Color::Rgb(0xf1, 0xfa, 0x8c);
pub(crate) const CRASHED_BACKDROP: Color = Color::Rgb(0xff, 0x55, 0x55);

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

    /// THE DE-SYNC TINTS: forty-two exact colors, pinned — the 21
    /// shades each through the magenta and the cyan tint (the
    /// lerp's `9/16`, literal by literal) — all 42 distinct, and
    /// none among the 21 shades: the tinted band never masquerades
    /// as the still.
    #[test]
    fn the_desync_tints_carry_their_exact_shades_and_all_differ() {
        use super::DESYNC_CYAN;
        use super::DESYNC_MAGENTA;
        use super::necro_shade;
        use super::proc_shade;
        use super::skull_shade;
        use super::tint_toward;

        use ratatui::style::Color;

        let magenta = [
            // necro
            Color::Rgb(0xee, 0x95, 0xdf),
            Color::Rgb(0xe4, 0x8e, 0xd7),
            Color::Rgb(0xda, 0x87, 0xce),
            Color::Rgb(0xcf, 0x80, 0xc6),
            Color::Rgb(0xc5, 0x79, 0xbd),
            Color::Rgb(0xbb, 0x72, 0xb5),
            Color::Rgb(0xb0, 0x6b, 0xad),
            // skull
            Color::Rgb(0xfc, 0xae, 0xd4),
            Color::Rgb(0xf5, 0xa6, 0xc9),
            Color::Rgb(0xee, 0x9d, 0xbf),
            Color::Rgb(0xe6, 0x95, 0xb5),
            Color::Rgb(0xde, 0x8c, 0xaa),
            Color::Rgb(0xd7, 0x84, 0xa0),
            // proc
            Color::Rgb(0xe7, 0x9d, 0xcc),
            Color::Rgb(0xe0, 0x96, 0xc6),
            Color::Rgb(0xd9, 0x8f, 0xbf),
            Color::Rgb(0xd2, 0x88, 0xb8),
            Color::Rgb(0xcb, 0x81, 0xb2),
            Color::Rgb(0xc4, 0x7a, 0xab),
            Color::Rgb(0xbc, 0x73, 0xa5),
            Color::Rgb(0xb5, 0x6c, 0x9e),
        ];
        let cyan = [
            // necro
            Color::Rgb(0xad, 0xd4, 0xfe),
            Color::Rgb(0xa3, 0xcd, 0xf6),
            Color::Rgb(0x99, 0xc6, 0xed),
            Color::Rgb(0x8e, 0xbf, 0xe5),
            Color::Rgb(0x84, 0xb8, 0xdc),
            Color::Rgb(0x7a, 0xb1, 0xd4),
            Color::Rgb(0x6f, 0xaa, 0xcc),
            // skull
            Color::Rgb(0xbb, 0xed, 0xf3),
            Color::Rgb(0xb4, 0xe5, 0xe8),
            Color::Rgb(0xac, 0xdc, 0xde),
            Color::Rgb(0xa4, 0xd4, 0xd3),
            Color::Rgb(0x9d, 0xcb, 0xc9),
            Color::Rgb(0x96, 0xc3, 0xbf),
            // proc
            Color::Rgb(0xa6, 0xdc, 0xeb),
            Color::Rgb(0x9f, 0xd5, 0xe5),
            Color::Rgb(0x97, 0xce, 0xde),
            Color::Rgb(0x90, 0xc7, 0xd7),
            Color::Rgb(0x89, 0xc0, 0xd1),
            Color::Rgb(0x82, 0xb9, 0xca),
            Color::Rgb(0x7b, 0xb2, 0xc4),
            Color::Rgb(0x74, 0xab, 0xbd),
        ];
        let shades: Vec<Color> = (0..7)
            .map(necro_shade)
            .chain((0..6).map(skull_shade))
            .chain((0..8).map(proc_shade))
            .collect();
        let mut tinted = Vec::with_capacity(42);
        for (k, shade) in shades.iter().copied().enumerate() {
            let m = tint_toward(shade, DESYNC_MAGENTA);
            assert_eq!(m, magenta[k], "the magenta tint of shade {k}");
            let c = tint_toward(shade, DESYNC_CYAN);
            assert_eq!(c, cyan[k], "the cyan tint of shade {k}");
            tinted.push(m);
            tinted.push(c);
        }
        for (i, tint) in tinted.iter().enumerate() {
            assert!(
                !shades.contains(tint),
                "tint {i} is one of the 21 shades: {tint:?}"
            );
            for (j, other) in tinted.iter().enumerate() {
                assert!(i == j || tint != other, "tints {i} and {j} collide");
            }
        }
    }
}
