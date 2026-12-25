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
//! same role names, resolved at boot from the client's layered theme
//! read (a cosmetic preference never fails a boot: an absent section,
//! an unreadable file, or a name off the roster all read the mode's
//! default). The session's palette movers after boot: the setting
//! page's theme rows (their step breathes the candidate while the
//! cursor stands on the row, the save landing the choice), the mode
//! flip (the
//! corner's click, `0`) re-resolves the other mode, and the setting
//! file's live ear re-resolves the whole read on a settled edit (a
//! yaml config apply re-themes nothing — the file is the one
//! mid-session voice from disk). Nothing anywhere persists. The
//! rows' preview is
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
//! THE MODES: two, light and dark — the roster carries the curated
//! cuts per mode (`palettes.rs` the data home beside these laws),
//! the launch pair leading and the Ghostty families following, the
//! dark seat the tree's own Dracula cut, the
//! light the family's light cut (`dracula-light`). The setting page
//! speaks both families — each mode's rows step their mode's roster,
//! the other mode's a flip away. The accents ride the terminal's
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

/// The roster's whole body of cuts — one const per spoken name,
/// data beside the laws.
mod palettes;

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

/// The interface's two modes — the setting page's rosters are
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

/// The session's mode STATE — the two pinned modes and the system
/// state, the mode FOLLOWING the operating system's appearance
/// instead of pinning one. The following state carries its concrete
/// answer (the palette's mode and the flip's exit referent — the
/// answer is adopted once at the state's entry, not re-asked every
/// frame). Its entries: a boot whose source leaf reads `system`, the
/// setting page's radio choice, and the live ear's re-resolve of a
/// hot `theme.default: system`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ModeState {
    /// The light mode, pinned — ☀.
    Light,
    /// The dark mode, pinned — ☾.
    Dark,
    /// Following the machine — 𝐀 (the nerd face its own); the carried
    /// mode is the appearance's adopted answer.
    System(Mode),
}

impl ModeState {
    /// The concrete mode the palette resolution serves — the state's
    /// own answer while following, the state itself while pinned.
    pub(crate) fn mode(self) -> Mode {
        match self {
            ModeState::Light => Mode::Light,
            ModeState::Dark => Mode::Dark,
            ModeState::System(mode) => mode,
        }
    }

    /// The state's persistence word — the `theme.default` leaf the
    /// setting file carries for this state (the flip's direct write,
    /// the radios' ink stamp).
    pub(crate) fn leaf(self) -> crate::config::DefaultMode {
        match self {
            ModeState::Light => crate::config::DefaultMode::Light,
            ModeState::Dark => crate::config::DefaultMode::Dark,
            ModeState::System(_) => crate::config::DefaultMode::System,
        }
    }

    /// THE FLIP: a pinned state lands on its opposite, pinned; the
    /// system state lands on the DISPLAYED mode's opposite, manual —
    /// the toggle's own meaning. The following state re-enters only
    /// through the setting page's radio, a hot `theme.default:
    /// system`, or the next boot's source.
    pub(crate) fn flip(self) -> Self {
        match self {
            ModeState::Light => ModeState::Dark,
            ModeState::Dark => ModeState::Light,
            ModeState::System(mode) => ModeState::from(mode.flip()),
        }
    }
}

impl From<Mode> for ModeState {
    fn from(mode: Mode) -> Self {
        match mode {
            Mode::Light => ModeState::Light,
            Mode::Dark => ModeState::Dark,
        }
    }
}

/// The launch roster: the mode's cuts in the dialog's own order —
/// the ruled pair leading, the curated Ghostty families following
/// (each name kebab, the config's leaves and the dialog's rows
/// saying these exact words; each palette const its family's cut).
/// Static per mode — the dialog builds its rows from it once at
/// open.
fn roster(mode: Mode) -> &'static [(&'static str, Palette)] {
    match mode {
        Mode::Light => &[
            ("dracula-light", Palette::DRACULA_LIGHT),
            ("gruvbox-light", Palette::GRUVBOX_LIGHT),
            ("solarized-light", Palette::SOLARIZED_LIGHT),
            ("catppuccin-latte", Palette::CATPPUCCIN_LATTE),
            ("rose-pine-dawn", Palette::ROSE_PINE_DAWN),
            ("everforest-light", Palette::EVERFOREST_LIGHT),
            ("one-light", Palette::ONE_LIGHT),
            ("flexoki-light", Palette::FLEXOKI_LIGHT),
            ("github-light", Palette::GITHUB_LIGHT),
        ],
        Mode::Dark => &[
            ("dracula", Palette::DRACULA),
            ("gruvbox-dark", Palette::GRUVBOX_DARK),
            ("nord", Palette::NORD),
            ("tokyo-night", Palette::TOKYO_NIGHT),
            ("catppuccin-mocha", Palette::CATPPUCCIN_MOCHA),
            ("kanagawa", Palette::KANAGAWA),
            ("rose-pine", Palette::ROSE_PINE),
            ("everforest-dark", Palette::EVERFOREST_DARK),
            ("one-dark", Palette::ONE_DARK),
        ],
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
/// mode-scoped snapshot's words), the same cuts in the roster's own
/// order.
pub(crate) fn roster_names(mode: Mode) -> &'static [&'static str] {
    match mode {
        Mode::Light => &[
            "dracula-light",
            "gruvbox-light",
            "solarized-light",
            "catppuccin-latte",
            "rose-pine-dawn",
            "everforest-light",
            "one-light",
            "flexoki-light",
            "github-light",
        ],
        Mode::Dark => &[
            "dracula",
            "gruvbox-dark",
            "nord",
            "tokyo-night",
            "catppuccin-mocha",
            "kanagawa",
            "rose-pine",
            "everforest-dark",
            "one-dark",
        ],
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

/// The boot snapshot's seat: installed at boot, read by every
/// session this process opens (the version dialog's in-app restart
/// re-raises the world on the same boot's truth — the session law).
/// Mid-session the SESSION holds the live copy (`Session::theme_snapshot`)
/// — the setting file's ear re-reads it there, the boot's own truth
/// stays.
static SNAPSHOT: OnceLock<Snapshot> = OnceLock::new();

/// The boot snapshot, as installed.
pub(crate) fn boot_snapshot() -> &'static Snapshot {
    SNAPSHOT.get_or_init(|| [None, None])
}

/// The boot mode's seat: installed once at boot beside the snapshot,
/// the session's own starting STATE (the flip's arithmetic, the icon's
/// face and the radio's selection all ride it).
static BOOT_MODE: OnceLock<ModeState> = OnceLock::new();

/// The boot's resolved mode state, as installed — never installed (the
/// bare unit tests' world), the dark default pinned answers.
pub(crate) fn boot_mode() -> ModeState {
    *BOOT_MODE.get_or_init(|| ModeState::from(Mode::DEFAULT))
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

/// The machine's answer as the following state's carried mode — the
/// setting page's radio door (the boot's own blocking detect, its
/// answer adopted; unreadable, the dark default).
pub(crate) fn machine_appearance() -> Mode {
    appearance().unwrap_or(Mode::DEFAULT)
}

/// THE SOURCE CHAIN: the named source (the env first, then the
/// config's `default` leaf) names the boot's mode STATE — `light` and
/// `dark` pin it, `system` trusts the machine's appearance (adopting
/// its answer as the carried mode), an unpinned chain or an
/// unreadable machine reads the dark default pinned. Pure, so the
/// pins table the whole law.
fn resolve_state(
    source: Option<crate::config::DefaultMode>,
    appearance: Option<Mode>,
) -> ModeState {
    match source {
        Some(crate::config::DefaultMode::Light) => ModeState::Light,
        Some(crate::config::DefaultMode::Dark) => ModeState::Dark,
        Some(crate::config::DefaultMode::System) => {
            ModeState::System(appearance.unwrap_or(Mode::DEFAULT))
        }
        None => ModeState::from(Mode::DEFAULT),
    }
}

/// The boot's config read: the per-mode name snapshot AND the mode's
/// source leaf, one read for both (the boot reads the config once).
/// The setting file detected owns the read (the detection law), the
/// yaml's `[ui]` the legacy read beneath — and the same leniency the
/// glyph layer speaks: a missing file, an unreadable one, or an
/// invalid value skips the layer whole (a cosmetic preference never
/// fails a boot).
fn read_boot(
    explicit_config: Option<&Path>,
    explicit_setting: Option<&Path>,
) -> (Snapshot, Option<crate::config::DefaultMode>) {
    let setting = crate::config::setting::resolve(explicit_setting, explicit_config);
    crate::config::client::read_client_theme(&setting, explicit_config)
        .map(|theme| snapshot_of_theme(&theme))
        .unwrap_or(([None, None], None))
}

/// The theme read against the roster — the boot's read and the live
/// ear's ONE shared law: each name matched to its mode's roster (an
/// unknown name is the layer absent, the mode's default serves), the
/// source leaf riding beside. Pure over the parsed section.
pub(crate) fn snapshot_of_theme(
    theme: &crate::config::UiTheme,
) -> (Snapshot, Option<crate::config::DefaultMode>) {
    let map = |name: Option<&String>, mode: Mode| {
        name.and_then(|spoken| {
            roster(mode)
                .iter()
                .find(|(known, _)| *known == spoken)
                .map(|(known, _)| *known)
        })
    };
    (
        [
            map(theme.light.as_ref(), Mode::Light),
            map(theme.dark.as_ref(), Mode::Dark),
        ],
        theme.default,
    )
}

/// The ui document's theme read — the setting file's whole document
/// mapped through [`snapshot_of_theme`] (the ear's stroke carries the
/// file's truth; a document with no theme section reads the layer
/// absent).
pub(crate) fn snapshot_of(
    ui: &crate::config::Ui,
) -> (Snapshot, Option<crate::config::DefaultMode>) {
    ui.theme
        .as_ref()
        .map(snapshot_of_theme)
        .unwrap_or(([None, None], None))
}

/// The mode the chain names NOW — the boot's resolve and the live
/// ear's re-resolve through the same door: the env first, then the
/// read's source leaf, `system` asking the machine's appearance once
/// and adopting its answer as the carried mode (the boot's own ask,
/// repeated — the setting file's events are the once-at-boot law's
/// named exception).
pub(crate) fn state_of(source: Option<crate::config::DefaultMode>) -> ModeState {
    resolve_state(env_source().or(source), appearance())
}

/// THE BOOT INSTALL: resolve the boot's mode state through the source
/// chain (the env first, then the read's `default` leaf, then the
/// machine's appearance, then dark), install it beside the snapshot,
/// and point the active palette at the state's mode's resolution. The
/// TUI calls this once at the raise's head, before the splash paints —
/// the splash is the palette's first reader, the session reads the
/// state through [`boot_mode`].
pub(crate) fn install_boot(explicit_config: Option<&Path>, explicit_setting: Option<&Path>) {
    let (snapshot, source) = read_boot(explicit_config, explicit_setting);
    let _ = SNAPSHOT.set(snapshot);
    let state = state_of(source);
    let _ = BOOT_MODE.set(state);
    let mode = state.mode();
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

pub(crate) const SEAL_WIDTH: u16 = 17;

pub(crate) fn seal_block(
    sealed: bool,
    glyphs: &crate::cli::glyphs::Glyphs,
) -> ratatui::text::Line<'static> {
    let (icon, label) = if sealed {
        (glyphs.lock, " Config sealed ")
    } else {
        (glyphs.unlock, " Config open   ")
    };
    let cyan = Style::new().fg(working());
    ratatui::text::Line::from(vec![
        Span::raw(" "),
        Span::styled(icon, cyan.add_modifier(ratatui::style::Modifier::BOLD)),
        Span::styled(label, cyan),
    ])
}

/// The strip's mode icon — the corner affordance: the CURRENT
/// mode's glyph (the sun while light, the moon while dark), the
/// pair per the glyph theme's own chain (the text glyphs the
/// default, the nerd pair under the flag), the key's voice. The
/// click target's rect is the draw's arithmetic; this is the face
/// alone.
pub(crate) fn mode_icon(state: ModeState, glyphs: &crate::cli::glyphs::Glyphs) -> Span<'static> {
    let glyph = match state {
        ModeState::Light => glyphs.sun,
        ModeState::Dark => glyphs.moon,
        ModeState::System(_) => glyphs.system,
    };
    Span::styled(glyph.to_owned(), Style::new().fg(key()))
}

#[cfg(test)]
mod tests;
