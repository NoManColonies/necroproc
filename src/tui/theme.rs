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
//! THE RUNTIME TABLE: the roles are no longer compile-time consts —
//! one [`Palette`] of named roles is the ACTIVE palette behind the
//! same role names, resolved ONCE at boot from the config's
//! `ui.theme` snapshot (a cosmetic preference never fails a boot:
//! an absent section, an unreadable file, or a name off the roster
//! all read the mode's default). The session is the palette's only
//! mover after boot — the theme dialog's Enter commits one for the
//! session, the mode flip (the corner's click, `0`) re-resolves the
//! other mode, and nothing anywhere persists. The hover's preview is
//! a BREATH: [`Swap`] points the active palette elsewhere for one
//! frame's paint and restores it at the drop — the session's own
//! choice never moved, so Esc's rollback is the close itself.
//!
//! THE SURFACES: the whole page washes in [`page`] — the splash's
//! backdrop re-homed — and every section that renders its own floor
//! recesses onto [`panel`], so the page reads as a field and the
//! panels as objects on it: the monitor's output pane, the
//! dashboard's two halves (the rows striped by [`panel_stripe`], the
//! selected row carrying the gutter's caret — no lit floor of its
//! own), the floating dialog glasses. The shades are one family per
//! palette — ordered panel < stripe < page so the distinction never
//! inverts.
//!
//! THE MODES: two, light and dark — the launch roster carries one
//! palette per mode, the dark seat the tree's own Dracula cut, the
//! light the family's light cut (`dracular-light`). The dialog lists
//! the CURRENT mode's names only — a mode's other themes are a flip
//! away, never a cross-family Enter. The accents ride the terminal's
//! ANSI palette by choice: the interface's fg voices agree with the
//! child pane's own ANSI colors, so a terminal theme that remaps its
//! sixteen colors moves both together. The light cut keeps that law
//! where the wash can carry it (the greens, the cyans, the reds, the
//! blue) and re-cuts where it cannot (the key's ink, the yellow
//! family's gold) — the palette decides, that is the Role Law.

use std::path::Path;
use std::sync::OnceLock;
use std::sync::RwLock;

use ratatui::style::Color;
use ratatui::style::Style;
use ratatui::text::Span;

/// One palette of named roles: every color the interface speaks, one
/// field each — data, not a diff. The session resolves one at boot
/// and hands it around by value; the accessors below read the ACTIVE
/// one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Palette {
    /// The whole page's wash — every frame's first paint, the chrome
    /// standing fg-only on it, the panels recessing off it.
    pub(crate) page: Color,
    /// The sections' floor — recessed off the page, so a panel reads
    /// as distinct: the monitor's output pane, the dashboard's
    /// halves, the dialog glasses.
    pub(crate) panel: Color,
    /// The tree's even rows — one breath off the panel floor: the
    /// stripe the dashboard's rows alternate (odd rows ride the
    /// floor).
    pub(crate) panel_stripe: Color,
    /// The purple ramp, bright falling to dark — the chrome's
    /// gradient vocabulary (the boot logo shades through its own
    /// ramps below, not this one).
    pub(crate) ramp: [Color; 6],
    /// The de-sync's magenta — the TV de-sync's magenta filter tints
    /// the band's shades toward it, the tear's warm voice.
    pub(crate) desync_magenta: Color,
    /// The de-sync's cyan — the tear's cold voice, the tint's other
    /// end.
    pub(crate) desync_cyan: Color,
    /// The alive green — the state glyph and word, the horde's alive
    /// bucket: a process that runs and answers.
    pub(crate) alive: Color,
    /// The working cyan — the `*-ing` states and the horde's
    /// in-progress bucket: work in motion, not a result.
    pub(crate) working: Color,
    /// The degraded yellow — the degraded run and the deps-failed
    /// hold: a human should look, but neither is the corpse's alarm.
    pub(crate) degraded: Color,
    /// The crashed red — the corpse's own voice, glyph and word
    /// agree.
    pub(crate) crashed: Color,
    /// The ripple's backdrop twins — the accents' RGB bodies, the
    /// state families a row's ripple tints toward. These ride RGB by
    /// choice's price: a terminal that remaps its sixteen colors
    /// moves the fg voices but not these, so the peak may sit a hair
    /// off the glyph's own accent.
    pub(crate) alive_backdrop: Color,
    pub(crate) working_backdrop: Color,
    pub(crate) degraded_backdrop: Color,
    pub(crate) crashed_backdrop: Color,
    /// The warning yellow — a log line's WARN severity.
    pub(crate) warn: Color,
    /// The alarm red — a log line's ERROR severity (bold) and the
    /// footer's refusal prose: the interface's loudest voice.
    pub(crate) error: Color,
    /// The key white — the hint template's key spans, the action
    /// beside each receding dim.
    pub(crate) key: Color,
    /// The pin blue — the palette's thumbtack, in the CLI pin
    /// vocabulary's blue: the pinned fact rides the name wherever it
    /// speaks.
    pub(crate) pin: Color,
    /// The caret yellow — the modal lists' cursor mark, the
    /// operator's ruling in the gutter.
    pub(crate) caret: Color,
    /// The dim voice — the one color the whole page recedes to under
    /// a dialog, every fg/bg the field spoke giving way to it (the
    /// dialog's dimmed field rides it over the page's wash).
    pub(crate) dim_text: Color,
    /// The brand voice — the window's corner blocks' background, the
    /// page's own wash their fg, so a block reads as the theme's
    /// inversion. The palette names no literal primary; the purple IS
    /// the brand.
    pub(crate) brand: Color,
    /// THE LOGO RAMPS — the boot splash's three words, each shading
    /// through its own ramp between two endpoint fields. The grain
    /// draws every ramp's two extreme shades; the rows own the middle
    /// steps. The Role Law holds: the endpoints live here, and the
    /// splash names these shade roles, never a raw color.
    necro_light: Color,
    necro_deep: Color,
    skull_light: Color,
    skull_deep: Color,
    proc_light: Color,
    proc_deep: Color,
}

/// THE DARK SEAT — the tree's own Dracula cut, today's face verbatim.
/// The surfaces the purple-leaning greys the family orders; the
/// accents the terminal's ANSI slots; the backdrops Dracula's own
/// RGB; the brand the ramp's third step.
impl Palette {
    #[allow(clippy::excessive_precision)]
    pub(crate) const DRACULA: Palette = Palette {
        page: Color::Rgb(0x28, 0x2a, 0x36),
        panel: Color::Rgb(0x21, 0x22, 0x2c),
        panel_stripe: Color::Rgb(0x26, 0x28, 0x37),
        ramp: [
            Color::Rgb(0xf5, 0xed, 0xff),
            Color::Rgb(0xd9, 0xb8, 0xff),
            Color::Rgb(0xbd, 0x93, 0xf9),
            Color::Rgb(0x8f, 0x5f, 0xe8),
            Color::Rgb(0x6a, 0x3f, 0xc0),
            Color::Rgb(0x47, 0x2a, 0x85),
        ],
        desync_magenta: Color::Rgb(0xff, 0x79, 0xc6),
        desync_cyan: Color::Rgb(0x8b, 0xe9, 0xfd),
        alive: Color::Green,
        working: Color::Cyan,
        degraded: Color::Yellow,
        crashed: Color::Red,
        alive_backdrop: Color::Rgb(0x50, 0xfa, 0x7b),
        working_backdrop: Color::Rgb(0x8b, 0xe9, 0xfd),
        degraded_backdrop: Color::Rgb(0xf1, 0xfa, 0x8c),
        crashed_backdrop: Color::Rgb(0xff, 0x55, 0x55),
        warn: Color::Yellow,
        error: Color::Red,
        key: Color::White,
        pin: Color::Blue,
        caret: Color::Yellow,
        dim_text: Color::Rgb(0x62, 0x72, 0xa4),
        // The ramp's third step — the brand voice.
        brand: Color::Rgb(0xbd, 0x93, 0xf9),
        necro_light: Color::Rgb(0xd9, 0xb8, 0xff),
        necro_deep: Color::Rgb(0x4b, 0x5a, 0x8c),
        skull_light: Color::Rgb(0xf9, 0xf2, 0xe5),
        skull_deep: Color::Rgb(0xa3, 0x92, 0x6f),
        proc_light: Color::Rgb(0xc8, 0xcb, 0xd4),
        proc_deep: Color::Rgb(0x56, 0x5b, 0x6b),
    };
}

/// THE LIGHT SEAT — the family's light cut, hand-turned from the
/// same voices: Dracula's own foreground as the wash, the surfaces
/// the purple-leaning light greys ordered the same way, the accents
/// the ANSI slots where the wash can carry them and re-cut where it
/// cannot (the key's ink the dark seat's own wash, the yellow family
/// a deepened gold — yellow on a light wash is a whisper), the
/// brand the family purple deep enough to read. The logo ramps
/// re-cut to inks that read on the light field.
impl Palette {
    pub(crate) const DRACULAR_LIGHT: Palette = Palette {
        page: Color::Rgb(0xf8, 0xf8, 0xf2),
        panel: Color::Rgb(0xe2, 0xe2, 0xdc),
        panel_stripe: Color::Rgb(0xef, 0xef, 0xe8),
        ramp: [
            Color::Rgb(0xf2, 0xec, 0xff),
            Color::Rgb(0xdc, 0xc8, 0xff),
            Color::Rgb(0x9f, 0x79, 0xf2),
            Color::Rgb(0x6c, 0x39, 0x92),
            Color::Rgb(0x52, 0x2b, 0x77),
            Color::Rgb(0x3a, 0x1d, 0x56),
        ],
        desync_magenta: Color::Rgb(0xff, 0x79, 0xc6),
        desync_cyan: Color::Rgb(0x8b, 0xe9, 0xfd),
        alive: Color::Green,
        working: Color::Cyan,
        degraded: Color::Rgb(0xb5, 0x89, 0x00),
        crashed: Color::Red,
        alive_backdrop: Color::Rgb(0x50, 0xfa, 0x7b),
        working_backdrop: Color::Rgb(0x8b, 0xe9, 0xfd),
        degraded_backdrop: Color::Rgb(0xf1, 0xfa, 0x8c),
        crashed_backdrop: Color::Rgb(0xff, 0x55, 0x55),
        warn: Color::Rgb(0xb5, 0x89, 0x00),
        error: Color::Red,
        key: Color::Rgb(0x28, 0x2a, 0x36),
        pin: Color::Blue,
        caret: Color::Rgb(0xb5, 0x89, 0x00),
        dim_text: Color::Rgb(0x5b, 0x66, 0x90),
        // The ramp's fourth step — the brand voice, deep enough to
        // read on the light wash.
        brand: Color::Rgb(0x6c, 0x39, 0x92),
        necro_light: Color::Rgb(0x8b, 0x7f, 0xc7),
        necro_deep: Color::Rgb(0x3b, 0x35, 0x68),
        skull_light: Color::Rgb(0xa8, 0x98, 0x78),
        skull_deep: Color::Rgb(0x55, 0x48, 0x3a),
        proc_light: Color::Rgb(0x8a, 0x8f, 0xa0),
        proc_deep: Color::Rgb(0x3a, 0x3e, 0x4c),
    };
}

/// The interface's two modes — the dialog is mode-scoped, the roster
/// per mode, the boot's default dark (no config at all boots today's
/// face).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    /// The light mode — the roster's light cut serves it.
    Light,
    /// The dark mode — the roster's dark seat serves it, the boot's
    /// own default.
    Dark,
}

impl Mode {
    /// The boot's default: no config at all is today's face.
    pub(crate) const DEFAULT: Mode = Mode::Dark;

    /// The other mode — the flip's whole arithmetic.
    pub(crate) fn flip(self) -> Self {
        match self {
            Mode::Light => Mode::Dark,
            Mode::Dark => Mode::Light,
        }
    }

    /// The per-mode tables' index — the snapshot's and the picks'
    /// slots.
    pub(crate) fn index(self) -> usize {
        match self {
            Mode::Light => 0,
            Mode::Dark => 1,
        }
    }
}

/// The launch roster: one palette per mode, each with its spoken
/// name (kebab — the config's leaves and the dialog's rows say these
/// exact words). The structure carries many per mode; the launch
/// membership is the user's ruled pair.
fn roster(mode: Mode) -> &'static [(&'static str, Palette)] {
    match mode {
        Mode::Light => &[("dracular-light", Palette::DRACULAR_LIGHT)],
        Mode::Dark => &[("dracula", Palette::DRACULA)],
    }
}

/// The mode's default palette — the roster's own head, the leniency
/// floor every absent or unknown name lands on.
pub(crate) fn default_palette(mode: Mode) -> Palette {
    roster(mode)[0].1
}

/// The mode's default name — the same floor, spoken.
pub(crate) fn default_name(mode: Mode) -> &'static str {
    roster(mode)[0].0
}

/// The mode's roster, spoken — the theme dialog's own list (the
/// mode-scoped snapshot's words).
pub(crate) fn roster_names(mode: Mode) -> &'static [&'static str] {
    match mode {
        Mode::Light => &["dracular-light"],
        Mode::Dark => &["dracula"],
    }
}

/// A name looked up in the mode's roster — the exact kebab match.
fn find(mode: Mode, name: &str) -> Option<Palette> {
    roster(mode)
        .iter()
        .find(|(spoken, _)| *spoken == name)
        .map(|(_, palette)| *palette)
}

/// The boot-time snapshot: the config's per-mode selections, read
/// ONCE at boot (no hot-reload — a config apply mid-session
/// re-themes nothing), each name matched against its mode's roster
/// at the read (an unknown name is the layer absent, the default
/// serves).
pub(crate) type Snapshot = [Option<&'static str>; 2];

/// The mode's name this snapshot selects — the session's resolution
/// law: the session's own pick first, then the boot snapshot, then
/// the mode's default.
pub(crate) fn resolve_name(
    mode: Mode,
    pick: Option<&'static str>,
    snapshot: Option<&'static str>,
) -> &'static str {
    pick.or(snapshot).unwrap_or_else(|| default_name(mode))
}

/// The palette behind a spoken name — the exact roster match, the
/// default the leniency floor.
pub(crate) fn palette_of(mode: Mode, name: &str) -> Palette {
    find(mode, name).unwrap_or_else(|| default_palette(mode))
}

/// The full resolution: the palette the mode serves under the
/// session's pick and the boot snapshot.
pub(crate) fn resolve(
    mode: Mode,
    pick: Option<&'static str>,
    snapshot: Option<&'static str>,
) -> Palette {
    palette_of(mode, resolve_name(mode, pick, snapshot))
}

/// The boot snapshot's seat: installed once at boot, read by every
/// session this process opens (the version dialog's in-app restart
/// re-raises the world on the same boot's truth — the session law).
static SNAPSHOT: OnceLock<Snapshot> = OnceLock::new();

/// The boot snapshot, as installed.
pub(crate) fn boot_snapshot() -> &'static Snapshot {
    SNAPSHOT.get_or_init(|| [None, None])
}

/// The boot mode's seat: installed once at boot beside the snapshot,
/// the session's own starting mode (the flip's arithmetic, the
/// dialog's scope and the icon's face all ride it).
static BOOT_MODE: OnceLock<Mode> = OnceLock::new();

/// The boot's resolved mode, as installed — never installed (the
/// bare unit tests' world), the dark default answers.
pub(crate) fn boot_mode() -> Mode {
    *BOOT_MODE.get_or_init(|| Mode::DEFAULT)
}

/// The mode source's word parse — kebab, the three values, anything
/// else absent. The env value rides in as a parameter so the pins
/// never touch the process env.
fn parse_mode_word(word: Option<&str>) -> Option<crate::config::DefaultMode> {
    match word {
        Some("system") => Some(crate::config::DefaultMode::System),
        Some("light") => Some(crate::config::DefaultMode::Light),
        Some("dark") => Some(crate::config::DefaultMode::Dark),
        _ => None,
    }
}

/// The source's env layer — `NECROPROC_THEME_DEFAULT`, the glyphs'
/// ladder shape: the env overrides the config's `default` leaf, an
/// unparsable or unknown value skips the layer (a cosmetic preference
/// never fails a boot).
fn env_source() -> Option<crate::config::DefaultMode> {
    parse_mode_word(
        std::env::var_os("NECROPROC_THEME_DEFAULT")
            .map(|value| value.to_string_lossy().into_owned())
            .as_deref(),
    )
}

/// The machine's appearance, asked once — the OS's own mode mapped
/// onto the palette's; `Unspecified` (no desktop opinion) and every
/// error (headless, no portal) read absent, the chain's dark
/// fallback serving both.
fn appearance() -> Option<Mode> {
    match dark_light::detect() {
        Ok(dark_light::Mode::Dark) => Some(Mode::Dark),
        Ok(dark_light::Mode::Light) => Some(Mode::Light),
        Ok(dark_light::Mode::Unspecified) | Err(_) => None,
    }
}

/// THE SOURCE CHAIN: the named source (the env first, then the
/// config's `default` leaf) names the boot's mode — `light` and
/// `dark` pin it, `system` trusts the machine's appearance, an
/// unpinned chain or an unreadable machine reads the dark default.
/// Pure, so the pins table the whole law.
fn resolve_mode(source: Option<crate::config::DefaultMode>, appearance: Option<Mode>) -> Mode {
    match source {
        Some(crate::config::DefaultMode::Light) => Mode::Light,
        Some(crate::config::DefaultMode::Dark) => Mode::Dark,
        Some(crate::config::DefaultMode::System) => appearance.unwrap_or(Mode::DEFAULT),
        None => Mode::DEFAULT,
    }
}

/// The boot's config read: the per-mode name snapshot AND the mode's
/// source leaf, one read for both (the boot reads the config once).
/// The same search the boot uses, the same leniency the glyph layer
/// speaks: a missing file, an unreadable one, or an invalid value
/// skips the layer whole (a cosmetic preference never fails a boot).
fn read_boot(explicit_config: Option<&Path>) -> (Snapshot, Option<crate::config::DefaultMode>) {
    let path = crate::config::resolve_path(explicit_config);
    if !path.exists() {
        return ([None, None], None);
    }
    let read = crate::config::read_ui_theme(&path).unwrap_or(None);
    let map = |name: Option<String>, mode: Mode| {
        name.and_then(|spoken| {
            roster(mode)
                .iter()
                .find(|(known, _)| *known == spoken)
                .map(|(known, _)| *known)
        })
    };
    match read {
        Some(theme) => (
            [map(theme.light, Mode::Light), map(theme.dark, Mode::Dark)],
            theme.default,
        ),
        None => ([None, None], None),
    }
}

/// THE BOOT INSTALL: resolve the boot's mode through the source
/// chain (the env first, then the config's `default`, then the
/// machine's appearance, then dark), install it beside the snapshot,
/// and point the active palette at that mode's resolution. The TUI
/// calls this once at the raise's head, before the splash paints —
/// the splash is the palette's first reader, the session reads the
/// mode through [`boot_mode`].
pub(crate) fn install_boot(explicit_config: Option<&Path>) {
    let (snapshot, source) = read_boot(explicit_config);
    let _ = SNAPSHOT.set(snapshot);
    let mode = resolve_mode(env_source().or(source), appearance());
    let _ = BOOT_MODE.set(mode);
    set_active(resolve(mode, None, snapshot[mode.index()]));
}

/// THE ACTIVE PALETTE: the one the accessors read, swapped whole.
/// The render is single-threaded (one draw closure per frame), the
/// lock uncontended — the guard is the shape, not the contention.
static ACTIVE: RwLock<Palette> = RwLock::new(Palette::DRACULA);

/// The active palette, copied out whole — the breath's reader and
/// the tests' own probe.
#[allow(dead_code)]
pub(crate) fn active() -> Palette {
    *ACTIVE.read().expect("the palette lock cannot be poisoned")
}

/// Point the active palette somewhere — the boot's install and the
/// session's commits and flips. The render reads through the
/// accessors alone; nothing outside this module may call it.
pub(crate) fn set_active(palette: Palette) {
    *ACTIVE.write().expect("the palette lock cannot be poisoned") = palette;
}

/// THE PREVIEW'S BREATH: the active palette pointed elsewhere for
/// one frame's paint — the theme dialog's hover showing the page
/// under the caret in the hovered palette — and restored at the
/// drop. The session's own choice never moved; the guard IS the
/// rollback.
pub(crate) struct Swap(Palette);

impl Swap {
    pub(crate) fn install(palette: Palette) -> Self {
        let previous = active();
        set_active(palette);
        Self(previous)
    }
}

impl Drop for Swap {
    fn drop(&mut self) {
        set_active(self.0);
    }
}

/// The active palette's page wash — every frame's first paint.
#[allow(dead_code)]
pub(crate) fn page() -> Color {
    active().page
}

#[allow(dead_code)]
pub(crate) fn panel() -> Color {
    active().panel
}

#[allow(dead_code)]
pub(crate) fn panel_stripe() -> Color {
    active().panel_stripe
}

#[allow(dead_code)]
pub(crate) fn ramp() -> [Color; 6] {
    active().ramp
}

#[allow(dead_code)]
pub(crate) fn desync_magenta() -> Color {
    active().desync_magenta
}

#[allow(dead_code)]
pub(crate) fn desync_cyan() -> Color {
    active().desync_cyan
}

#[allow(dead_code)]
pub(crate) fn alive() -> Color {
    active().alive
}

#[allow(dead_code)]
pub(crate) fn working() -> Color {
    active().working
}

#[allow(dead_code)]
pub(crate) fn degraded() -> Color {
    active().degraded
}

#[allow(dead_code)]
pub(crate) fn crashed() -> Color {
    active().crashed
}

#[allow(dead_code)]
pub(crate) fn alive_backdrop() -> Color {
    active().alive_backdrop
}

#[allow(dead_code)]
pub(crate) fn working_backdrop() -> Color {
    active().working_backdrop
}

#[allow(dead_code)]
pub(crate) fn degraded_backdrop() -> Color {
    active().degraded_backdrop
}

#[allow(dead_code)]
pub(crate) fn crashed_backdrop() -> Color {
    active().crashed_backdrop
}

#[allow(dead_code)]
pub(crate) fn warn() -> Color {
    active().warn
}

#[allow(dead_code)]
pub(crate) fn error() -> Color {
    active().error
}

#[allow(dead_code)]
pub(crate) fn key() -> Color {
    active().key
}

#[allow(dead_code)]
pub(crate) fn pin() -> Color {
    active().pin
}

#[allow(dead_code)]
pub(crate) fn caret() -> Color {
    active().caret
}

#[allow(dead_code)]
pub(crate) fn dim_text() -> Color {
    active().dim_text
}

#[allow(dead_code)]
pub(crate) fn brand() -> Color {
    active().brand
}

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
    lerp(active().necro_light, active().necro_deep, 7, level)
}

/// The skull's shade at `level` — six levels, `0` the light end and
/// `5` the deep: rows 1–4 own `1..=4`, the extremes the grain's.
pub(crate) fn skull_shade(level: usize) -> Color {
    lerp(active().skull_light, active().skull_deep, 6, level)
}

/// The `proc` word's shade at `level` — eight levels, `0` the light
/// end and `7` the deep: rows 0–5 own `1..=6` (the `p` descender's
/// rows clamp to the band's last), the extremes the grain's.
pub(crate) fn proc_shade(level: usize) -> Color {
    lerp(active().proc_light, active().proc_deep, 8, level)
}

/// The de-sync's tint: the shade `9/16` toward the tint — the
/// ramps' own integer lerp (seventeen levels, step nine:
/// round-half-up per channel), so the mix speaks the same arithmetic
/// the ramps do and never a float.
#[allow(dead_code)]
pub(crate) fn tint_toward(shade: Color, tint: Color) -> Color {
    lerp(shade, tint, 17, 9)
}

/// The ripple's mix: shade `permille` of 1001 toward the tint — the
/// ramps' own integer lerp (round-half-up per channel), so the
/// ripple's grades speak the same arithmetic the palette speaks and
/// never a float. `permille` is thousandths, `0..=1000`; the ramp's
/// own fn stays `u16`-narrow for its seven-step ramps, so this one
/// speaks the same formula in `u32` (255·1000 outgrows a u16).
#[allow(dead_code)]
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

/// The corner block: the brand voice as a unit — the text wrapped in
/// one cell of padding each side, every cell `bg` the brand's
/// purple, `fg` the page's wash, the letters BOLD — the identity
/// read at a glance. One helper, both corners (the logo leading the
/// tab strip, the version trailing the footer); identity chrome — no
/// click targets, no sink rows.
pub(crate) fn brand_block(text: &str) -> ratatui::text::Span<'static> {
    ratatui::text::Span::styled(
        format!(" {text} "),
        Style::new()
            .bg(brand())
            .fg(page())
            .add_modifier(ratatui::style::Modifier::BOLD),
    )
}

/// The version corner's block: ` v{version} ` — the mismatch
/// checker's own fact, read at build.
#[allow(dead_code)]
pub(crate) fn version_block() -> ratatui::text::Span<'static> {
    brand_block(concat!("v", env!("CARGO_PKG_VERSION")))
}

/// The strip's mode icon — the corner affordance: the CURRENT
/// mode's glyph (the sun while light, the moon while dark), the
/// pair per the glyph theme's own chain (the text glyphs the
/// default, the nerd pair under the flag), the key's voice. The
/// click target's rect is the draw's arithmetic; this is the face
/// alone.
pub(crate) fn mode_icon(mode: Mode, glyphs: &crate::cli::glyphs::Glyphs) -> Span<'static> {
    let glyph = match mode {
        Mode::Light => glyphs.sun,
        Mode::Dark => glyphs.moon,
    };
    Span::styled(glyph.to_owned(), Style::new().fg(key()))
}

#[cfg(test)]
mod tests;
