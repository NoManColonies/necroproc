//! The setting page: the world's fourth landing screen — the client's
//! own settings file on a face, the door 147 built for opened. The
//! body edits a DRAFT (born from the setting file's values when the
//! file exists, else from the live resolved winners): the glyph face,
//! the ring capacity, the light and dark palettes, the mode, and the
//! boot-skip switch, each row its field's label and value, the whole
//! block centered both axes (the tree body's own law). The RADIO
//! fields — the glyph face, both palettes, the mode — open the
//! SELECTOR PANE on space: a section right of config, the `│` bar in
//! the dim face between, the field's options the selectable list
//! (the cursor's yellow gutter, the current choice's filled disk),
//! the first option anchored to the field's own row. The pane's
//! focus: `←/→` and their `h`/`l` twins switch it between the two
//! panes, `esc` closes unlanded, space PICKS — the draft stamps (the
//! mode's pick the live move through the session's doors, the leaf
//! stamped behind it). NOTHING the draft holds lands in the file
//! until the save lands: `enter` opens the confirm glass and the
//! dispatch writes the file whole — the write the page's only act,
//! the ear taking the rest (the theme, the glyphs and the ring apply
//! live from the file's settle); `r` opens the reset glass and
//! restores the built-in defaults. The theme fields breathe: a
//! stepped palette previews LIVE while the cursor stands on the row,
//! and while the pane stands on one the WALKED OPTION speaks — any
//! departure restoring the session's face. The theme dialog this
//! page retires spoke one mode's roster; the page speaks both — the
//! spec its own law.

use crate::config::DefaultMode;
use crate::config::GlyphTheme;
use crate::config::Ui;
use crate::tui::capacity;
use crate::tui::session::Session;
use crate::tui::theme;

use super::modal::ConfirmAction;
use super::modal::Kind;

/// The rows' addresses — the draft's fields first (the user's order:
/// the glyph face, the ring, the palettes, the mode), the intro
/// switch last.
const GLYPH_ROW: usize = 0;
const RING_ROW: usize = 1;
const LIGHT_ROW: usize = 2;
const DARK_ROW: usize = 3;
const MODE_ROW: usize = 4;
const INTRO_ROW: usize = 5;
const ROW_COUNT: usize = 6;

/// The mode's own faces — the selector's options, the row's value
/// word, the pick's map (the index the move speaks).
const MODE_FACES: [&str; 3] = ["light", "dark", "system"];

/// The valid glyph faces' roster, spoken — space steps it. The
/// vocabulary's own order, the two faces the config names.
const GLYPH_FACES: [(&str, GlyphTheme); 2] = [
    ("ascii", GlyphTheme::Ascii),
    ("nerd-font", GlyphTheme::NerdFont),
];

/// The draft: the page's ink, every field editable and NONE of it
/// landed until the save writes the file (148's ear the only applier
/// — the session never takes a draft value directly). `default` is
/// the mode's own leaf: the radios stamp it (the save carries the
/// choice), the flip writes it direct (no glass — the page's
/// [`SettingPage::persist_flip`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Draft {
    glyphs: GlyphTheme,
    ring_capacity: usize,
    light: &'static str,
    dark: &'static str,
    skip_intro: bool,
    default: Option<DefaultMode>,
}

impl Draft {
    /// The built-in defaults — the reset's target and the absent
    /// layers' floor: the glyphs' ascii, the ring's default capacity,
    /// the modes' default palettes, the intro's false, the mode's
    /// leaf unset (the chain's fallback dark serving).
    fn builtin() -> Self {
        Self {
            glyphs: GlyphTheme::Ascii,
            ring_capacity: crate::util::logging::DEFAULT_RING_CAPACITY,
            light: theme::default_name(theme::Mode::Light),
            dark: theme::default_name(theme::Mode::Dark),
            skip_intro: false,
            default: None,
        }
    }

    /// The draft born from the setting file's own values — the
    /// detection law's read, the parsed document's set fields over
    /// the built-in floor (a field the file does not name reads its
    /// default, exactly as every reader speaks).
    fn from_file(ui: &Ui) -> Self {
        Self {
            glyphs: ui.glyphs.unwrap_or(GlyphTheme::Ascii),
            ring_capacity: ui
                .ring_capacity
                .unwrap_or(crate::util::logging::DEFAULT_RING_CAPACITY),
            skip_intro: ui.skip_intro.unwrap_or(false),
            default: ui.theme.as_ref().and_then(|theme| theme.default),
            light: ui
                .theme
                .as_ref()
                .and_then(|theme| theme.light.as_deref())
                .and_then(|spoken| spoken_name(theme::Mode::Light, spoken))
                .unwrap_or_else(|| theme::default_name(theme::Mode::Light)),
            dark: ui
                .theme
                .as_ref()
                .and_then(|theme| theme.dark.as_deref())
                .and_then(|spoken| spoken_name(theme::Mode::Dark, spoken))
                .unwrap_or_else(|| theme::default_name(theme::Mode::Dark)),
        }
    }

    /// The document whole — the save's serialization: every field,
    /// the unrowed leaf carried, the set-only shape the reader (and
    /// the migration's own writer) speak. The capacity is the draft's
    /// validated value; the palettes the roster's own names.
    fn to_document(&self) -> Ui {
        Ui {
            glyphs: Some(self.glyphs),
            ring_capacity: Some(self.ring_capacity),
            skip_intro: Some(self.skip_intro),
            theme: Some(crate::config::UiTheme {
                default: self.default,
                light: Some(self.light.to_owned()),
                dark: Some(self.dark.to_owned()),
            }),
        }
    }
}

/// A spoken name against the mode's roster — the exact kebab match,
/// `None` for anything else (the layer absent, the caller's default
/// serving). The draft birth's own leniency.
fn spoken_name(mode: theme::Mode, spoken: &str) -> Option<&'static str> {
    theme::roster_names(mode)
        .iter()
        .find(|known| **known == spoken)
        .copied()
}

/// The selector pane's seat — the field it opened from (the anchor
/// row) and the walked option. Opened by the radio fields' interact,
/// closed by the pick, `esc`, or any walk's departure.
struct Selector {
    /// The field row the pane serves — the options' vertical anchor.
    field: usize,
    /// The walked option (the gutter's yellow mark), seated on the
    /// current choice at the open.
    cursor: usize,
}

/// The two panes' focus — the config block or the standing selector.
/// `Right` only ever stands while a selector does (the walk, the
/// pick, and `esc` all return it left).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Focus {
    Left,
    Right,
}

/// The field's options, spoken — the selector's list. The glyph face
/// the vocabulary's two, the palettes their mode's rosters, the mode
/// its three faces.
fn options(field: usize) -> Vec<&'static str> {
    match field {
        GLYPH_ROW => GLYPH_FACES.iter().map(|(spoken, _)| *spoken).collect(),
        LIGHT_ROW => theme::roster_names(theme::Mode::Light).to_vec(),
        DARK_ROW => theme::roster_names(theme::Mode::Dark).to_vec(),
        _ => MODE_FACES.to_vec(),
    }
}

/// The setting page's seat: the draft, the walked row, the capacity's
/// open edit (the buffer and the seat it borrows), and the paths the
/// draft's birth and the save's write speak.
pub(super) struct SettingPage {
    /// The resolved setting path — the save's write target (flag, env
    /// or inference, 147's chain, fixed for the window's life exactly
    /// as the ear's).
    path: std::path::PathBuf,
    /// The resolved config path — the draft's resolved birth reads
    /// the yaml's legacy theme leaf beneath the absent file (the
    /// env's override word stays out of the draft: a process env does
    /// not persist into files).
    config: Option<std::path::PathBuf>,
    draft: Draft,
    cursor: usize,
    /// The capacity's open edit — `Some` while the field holds the
    /// caret: the buffer is the draft's value restated, digits land,
    /// backspace trims, space or any departure closing it (validated:
    /// a good parse lands, a bad one keeps the last-good and speaks
    /// the footer note).
    edit: Option<String>,
    /// The standing selector pane — `Some` while a radio field's
    /// options stand right of config.
    selector: Option<Selector>,
    /// The panes' focus — left while no selector stands.
    focus: Focus,
}

impl SettingPage {
    /// The page's seat at the boot: the paths stored, the draft at
    /// the built-in defaults (the window's swap-in re-borns it with
    /// the live truth before the first paint — the log page's own
    /// stand-in shape).
    pub(super) fn new(path: std::path::PathBuf, config: Option<std::path::PathBuf>) -> Self {
        Self {
            path,
            config,
            draft: Draft::builtin(),
            cursor: GLYPH_ROW,
            edit: None,
            selector: None,
            focus: Focus::Left,
        }
    }

    /// THE DRAFT'S BIRTH: the file's values when the file exists (the
    /// detection law's read), else the live resolved winners — the
    /// session's per-mode resolutions and the carried default leaf
    /// the caller gathered (the env's override word and the boot
    /// flag's overrides stay OUT of the draft: overrides are layers,
    /// never persisted values). The edit, if one stood, closes
    /// unvalidated — a birth is a departure.
    pub(super) fn reborn(&mut self, birth: &DraftBirth) {
        self.edit = None;
        self.draft = match crate::config::setting::load(&self.path) {
            Some(ui) => Draft::from_file(&ui),
            None => Draft {
                glyphs: birth.glyphs,
                ring_capacity: birth.capacity,
                light: birth.light,
                dark: birth.dark,
                skip_intro: self.intro_truth(),
                default: birth.default,
            },
        };
    }

    /// The intro's resolved truth beneath the overrides — the file's
    /// leaf when the file stands, else the yaml's (the boot's own
    /// chain, the flag and the env staying layers above). The
    /// winners' draft speaks it: a save or a flip's materialization
    /// never rewrites the intro the operator boots with.
    fn intro_truth(&self) -> bool {
        crate::config::client::read_client_skip_intro(&self.path, self.config.as_deref())
            .unwrap_or(false)
    }

    /// THE ARRIVAL'S WORD: the layered read's own default leaf — the
    /// file's when the file exists (the file birth carries its own,
    /// so the word rides unused), the yaml's legacy leaf beneath an
    /// absent file. The birth's gathered default: the env's override
    /// word stays out either way (overrides are layers, never
    /// persisted values).
    pub(super) fn source_leaf(&self) -> Option<DefaultMode> {
        crate::config::client::read_client_theme(&self.path, self.config.as_deref())
            .and_then(|theme| theme.default)
    }

    /// The capacity's live value — the window's swap-in and the
    /// tests' read.
    #[cfg(test)]
    pub(super) fn draft(&self) -> &Draft {
        &self.draft
    }

    /// The draft's mode leaf — the stamps' read (the field private
    /// past the page's own tests).
    #[cfg(test)]
    pub(super) fn default_leaf(&self) -> Option<crate::config::DefaultMode> {
        self.draft.default
    }

    /// The page's palette breath: the stepped palette while the
    /// cursor stands on a theme row — the frame paints in it (the
    /// dialog's whole-frame machinery, inherited), the departure
    /// restoring the session's face by the breath's simple absence.
    /// While a selector stands on a theme field the WALKED OPTION
    /// speaks (the pane's own preview — the walk re-breathes live,
    /// the pick landing the draft's stamp, `esc` restoring the
    /// draft's word). `None` everywhere else.
    pub(super) fn preview_palette(&self) -> Option<theme::Palette> {
        if let Some(selector) = &self.selector {
            let names = options(selector.field);
            let walked = names[selector.cursor % names.len()];
            return match selector.field {
                LIGHT_ROW => Some(theme::palette_of(theme::Mode::Light, walked)),
                DARK_ROW => Some(theme::palette_of(theme::Mode::Dark, walked)),
                _ => self.cursor_breath(),
            };
        }
        self.cursor_breath()
    }

    /// The cursor's own breath — the draft's palette under the
    /// walked row.
    fn cursor_breath(&self) -> Option<theme::Palette> {
        match self.cursor {
            LIGHT_ROW => Some(theme::palette_of(theme::Mode::Light, self.draft.light)),
            DARK_ROW => Some(theme::palette_of(theme::Mode::Dark, self.draft.dark)),
            _ => None,
        }
    }

    /// THE SAVE'S GLASS: the draft serialized whole at open (the
    /// snapshot law — the write's exact bytes carried, computed once,
    /// the confirm's dispatch writing them verbatim), the question as
    /// title. The dispatch's write is the page's only landing. The
    /// mode's leaf rides in the document — the radios' stamps, the
    /// draft's own word.
    pub(super) fn save_glass(&self) -> Kind {
        let body = crate::config::setting::render(&self.draft.to_document());
        Kind::confirm(
            "save settings to necroproc-setting.toml?",
            ConfirmAction::SaveSetting {
                path: self.path.clone(),
                body,
            },
        )
    }

    /// THE RADIO'S INK: the picked mode stamps the draft's leaf. The
    /// session's live move is the caller's doors ([`Session::
    /// pin_mode`]/[`Session::follow_system`]); the stamp is the page's
    /// own — the save, when it comes, carries the choice into the
    /// file (the mode's persistence through the page's law: nothing
    /// lands until the save).
    pub(super) fn stamp_default(&mut self, leaf: crate::config::DefaultMode) {
        self.draft.default = Some(leaf);
    }

    /// THE FLIP'S PERSISTENCE (the user's word): the corner's and
    /// `0`'s move lands the leaf in the file DIRECTLY — no glass. The
    /// bytes: the file's own truth restated whole with the leaf
    /// stamped when the file parses; the resolved winners'
    /// materialization when no file stands (the first flip on a bare
    /// boot borns the file — the migration's offer closing with it).
    /// A present-but-unparsable file declines the write (`None`): the
    /// bytes would bury the operator's mid-edit, and the ring's warn
    /// speaks instead — the live flip stands until the next boot. The
    /// standing draft's leaf stamps too, so a later save carries the
    /// flip rather than unwinding it. The write itself is the
    /// caller's (the keys' arm); 148's ear takes the rest — the
    /// stroke re-resolves and lands the same state, the write's own
    /// echo idempotent.
    pub(super) fn persist_flip(
        &mut self,
        leaf: crate::config::DefaultMode,
        birth: &DraftBirth,
    ) -> Option<String> {
        let mut document = if self.path.exists() {
            Draft::from_file(&crate::config::setting::load(&self.path)?)
        } else {
            Draft {
                glyphs: birth.glyphs,
                ring_capacity: birth.capacity,
                light: birth.light,
                dark: birth.dark,
                skip_intro: self.intro_truth(),
                default: Some(leaf),
            }
        };
        document.default = Some(leaf);
        self.draft.default = Some(leaf);
        Some(crate::config::setting::render(&document.to_document()))
    }

    /// The write's target — the keys' flip arm traces the path's
    /// truth beside the write's verdict.
    pub(super) fn write_path(&self) -> &std::path::Path {
        &self.path
    }

    /// THE RESET'S GLASS: the question as title; the dispatch
    /// restores the draft to the built-in defaults — the file and the
    /// session untouched.
    pub(super) fn reset_glass(&self) -> Kind {
        Kind::confirm(
            "restore the built-in defaults?",
            ConfirmAction::ResetSetting,
        )
    }

    /// THE RESET'S ACT — the dispatch's hand: the draft swaps to the
    /// vocabulary's own defaults, the edit closing whole (the file
    /// and the session untouched).
    pub(super) fn reset(&mut self) {
        self.edit = None;
        self.draft = Draft::builtin();
    }

    /// The page's walk: one step along the rows, WRAPPING both ends.
    /// A departure from an open edit validates it first (the walk
    /// leaves the field; the field closes), and a standing selector
    /// closes with it (the pane is a field's own seat — leaving the
    /// field closes the pane).
    fn walk(&mut self, step: isize) -> Option<String> {
        self.close_selector();
        let closed = self.close_edit();
        self.cursor = ((self.cursor as isize + step).rem_euclid(ROW_COUNT as isize)) as usize;
        closed
    }

    /// The selector's close — the pane folded, the focus returned
    /// left. No pick lands (the pane's own law: only space or the
    /// option's click lands).
    fn close_selector(&mut self) {
        self.selector = None;
        self.focus = Focus::Left;
    }

    /// The selector's open on the walked row — a radio field only
    /// (the glyph face, both palettes, the mode), the options seated
    /// on the field's current choice, the focus moving right. Any
    /// other row the open swallows (the capacity's edit and the
    /// intro's toggle keep their space arms).
    fn open_selector(&mut self, theme_mode: theme::ModeState) {
        if matches!(self.cursor, GLYPH_ROW | LIGHT_ROW | DARK_ROW | MODE_ROW) {
            let names = options(self.cursor);
            let seated = self.current_index(self.cursor, theme_mode, &names);
            self.selector = Some(Selector {
                field: self.cursor,
                cursor: seated,
            });
            self.focus = Focus::Right;
        }
    }

    /// The capacity edit's close, validated: a good parse lands in
    /// the draft (the range the resolution speaks), a bad one keeps
    /// the last-good and returns the footer note's prose.
    fn close_edit(&mut self) -> Option<String> {
        let text = self.edit.take()?;
        match text.trim().parse::<usize>() {
            Ok(value) if capacity::valid(value) => {
                self.draft.ring_capacity = value;
                None
            }
            _ => Some(format!(
                "ring capacity reads no number in range — kept {}",
                self.draft.ring_capacity
            )),
        }
    }

    /// THE INTERACT: space on the walked row (the focus left) — each
    /// field its own law. The radio fields (the glyph face, both
    /// palettes, the mode) OPEN their selector pane — the options
    /// seated on the field's current choice, the focus moving right;
    /// the stepping days retired. The capacity opens its edit (the
    /// caret in the seat); the intro toggles the draft. Enter is
    /// NEVER a field's: the key arm routes it to the save before
    /// this sees it.
    fn interact(&mut self, theme_mode: theme::ModeState) -> Option<String> {
        match self.cursor {
            GLYPH_ROW | LIGHT_ROW | DARK_ROW | MODE_ROW => {
                self.open_selector(theme_mode);
                None
            }
            RING_ROW => {
                if self.edit.is_none() {
                    self.edit = Some(self.draft.ring_capacity.to_string());
                    None
                } else {
                    self.close_edit()
                }
            }
            INTRO_ROW => {
                self.draft.skip_intro = !self.draft.skip_intro;
                None
            }
            _ => None,
        }
    }

    /// The field's current choice, as an option index — the seat the
    /// pane opens on (the disk's filled mark rides it too).
    fn current_index(
        &self,
        field: usize,
        theme_mode: theme::ModeState,
        names: &[&'static str],
    ) -> usize {
        match field {
            GLYPH_ROW => GLYPH_FACES
                .iter()
                .position(|(_, face)| *face == self.draft.glyphs)
                .unwrap_or(0),
            LIGHT_ROW => names
                .iter()
                .position(|name| *name == self.draft.light)
                .unwrap_or(0),
            DARK_ROW => names
                .iter()
                .position(|name| *name == self.draft.dark)
                .unwrap_or(0),
            _ => match theme_mode {
                theme::ModeState::Light => 0,
                theme::ModeState::Dark => 1,
                theme::ModeState::System(_) => 2,
            },
        }
    }

    /// THE PICK: space on the walked option (the focus right) — the
    /// pane closes and the option lands. The draft fields stamp
    /// their value; the mode's pick returns the live move to the
    /// caller (the session's doors apply it, the leaf stamped
    /// behind — the page never reaching past its own struct).
    fn pick(&mut self) -> Option<ModeMove> {
        let selector = self.selector.take()?;
        self.focus = Focus::Left;
        match selector.field {
            GLYPH_ROW => {
                self.draft.glyphs = GLYPH_FACES[selector.cursor % GLYPH_FACES.len()].1;
                None
            }
            LIGHT_ROW => {
                let roster = theme::roster_names(theme::Mode::Light);
                self.draft.light = roster[selector.cursor % roster.len()];
                None
            }
            DARK_ROW => {
                let roster = theme::roster_names(theme::Mode::Dark);
                self.draft.dark = roster[selector.cursor % roster.len()];
                None
            }
            _ => Some(match selector.cursor % MODE_FACES.len() {
                0 => ModeMove::Pin(theme::Mode::Light),
                1 => ModeMove::Pin(theme::Mode::Dark),
                _ => ModeMove::System,
            }),
        }
    }

    /// The page's keys — the arm's whole law in one method. The
    /// focus left: the walk (the arrows, their un-advertised twins —
    /// a standing selector and a standing edit close on the
    /// departure), space's interact, `→`/`l` the walked radio
    /// field's pane (the other rows swallow), `r` the reset glass,
    /// enter the save glass (ALWAYS the save — a standing edit closes
    /// validated first: the save names the draft whole). The focus
    /// right (a selector stands): the arrows walk the options, space
    /// PICKS, `←`/`h` close unlanded — `esc` the same close, enter
    /// STILL the save. The glass, when one rises, the note
    /// prose, when one speaks, and the pick's move, when one lands —
    /// the caller's three lands.
    pub(super) fn key(
        &mut self,
        code: crossterm::event::KeyCode,
        theme_mode: theme::ModeState,
    ) -> (Option<Kind>, Option<String>, Option<ModeMove>) {
        match code {
            crossterm::event::KeyCode::Up | crossterm::event::KeyCode::Char('k') => {
                match self.focus {
                    Focus::Right => {
                        self.walk_options(-1);
                        (None, None, None)
                    }
                    Focus::Left => (None, self.walk(-1), None),
                }
            }
            crossterm::event::KeyCode::Down | crossterm::event::KeyCode::Char('j') => {
                match self.focus {
                    Focus::Right => {
                        self.walk_options(1);
                        (None, None, None)
                    }
                    Focus::Left => (None, self.walk(1), None),
                }
            }
            // THE PAIR: `←`/`h` close the standing pane — unlanded,
            // `esc`'s own law — swallowing while none stands;
            // `→`/`l` open the walked radio field's pane (the
            // interact's open, the focus moving right), swallowing on
            // the other rows and while the pane stands.
            crossterm::event::KeyCode::Left | crossterm::event::KeyCode::Char('h') => {
                if self.selector.is_some() {
                    self.close_selector();
                }
                (None, None, None)
            }
            crossterm::event::KeyCode::Right | crossterm::event::KeyCode::Char('l') => {
                if self.selector.is_none() {
                    self.open_selector(theme_mode);
                }
                (None, None, None)
            }
            crossterm::event::KeyCode::Char(' ') => match self.focus {
                Focus::Right => {
                    let r#move = self.pick();
                    (None, None, r#move)
                }
                Focus::Left => (None, self.interact(theme_mode), None),
            },
            crossterm::event::KeyCode::Esc => {
                // The pane's close, unlanded — the chooser's own
                // courtesy. No pane stands, the key swallows.
                self.close_selector();
                (None, None, None)
            }
            crossterm::event::KeyCode::Backspace => {
                // The edit's trim — only while the field holds the
                // caret; any other row swallows it.
                if let Some(text) = self.edit.as_mut() {
                    text.pop();
                }
                (None, None, None)
            }
            crossterm::event::KeyCode::Char(digit)
                if self.edit.is_some() && digit.is_ascii_digit() =>
            {
                // The edit's landing — digits only while the caret
                // stands in the capacity's seat.
                if let Some(text) = self.edit.as_mut() {
                    text.push(digit);
                }
                (None, None, None)
            }
            crossterm::event::KeyCode::Enter => {
                // THE SAVE, ALWAYS: the pane folds and the field's
                // edit closes (a departure is a departure), the glass
                // rises.
                self.close_selector();
                let note = self.close_edit();
                (Some(self.save_glass()), note, None)
            }
            crossterm::event::KeyCode::Char('r') => {
                self.close_selector();
                (Some(self.reset_glass()), None, None)
            }
            _ => (None, None, None),
        }
    }

    /// The selector's option walk — one step along the pane's list,
    /// WRAPPING both ends.
    fn walk_options(&mut self, step: isize) {
        if let Some(selector) = self.selector.as_mut() {
            let count = options(selector.field).len() as isize;
            selector.cursor = ((selector.cursor as isize + step).rem_euclid(count)) as usize;
        }
    }

    /// A row click's whole law — the walk's seat plus the interact on
    /// the row it chose (the filter boxes' own shape: the click IS
    /// the space on the row it chose). A standing edit validates
    /// FIRST (the click is a departure from the field it leaves);
    /// a standing selector folds the same way (a radio field's click
    /// re-opens its pane seated).
    pub(super) fn click_row(
        &mut self,
        index: usize,
        theme_mode: theme::ModeState,
    ) -> Option<String> {
        let note = self.close_edit();
        self.close_selector();
        self.cursor = index;
        note.or(self.interact(theme_mode))
    }

    /// An option click's whole law — the pane's cursor seats the
    /// clicked option and the pick lands (the click IS the space on
    /// the option it chose). No pane stands, nothing lands.
    pub(super) fn click_option(&mut self, index: usize) -> Option<ModeMove> {
        if let Some(selector) = self.selector.as_mut() {
            selector.cursor = index;
        }
        self.pick()
    }

    /// The page's test reads — the selector's seat, the panes'
    /// focus, the walked row.
    #[cfg(test)]
    pub(super) fn selector_seat(&self) -> Option<(usize, usize)> {
        self.selector.as_ref().map(|s| (s.field, s.cursor))
    }

    #[cfg(test)]
    pub(super) fn focus_right(&self) -> bool {
        self.focus == Focus::Right
    }

    #[cfg(test)]
    pub(super) fn edit_text(&self) -> Option<&str> {
        self.edit.as_deref()
    }

    #[cfg(test)]
    pub(super) fn cursor(&self) -> usize {
        self.cursor
    }
}

/// The draft's resolved birth — the file absent's winners, gathered
/// by the caller (the window holds the tee's live capacity, the
/// session holds the per-mode resolutions, the glyphs' statics speak
/// through [`crate::cli::glyphs::named_theme`]).
pub(super) struct DraftBirth {
    glyphs: GlyphTheme,
    capacity: usize,
    light: &'static str,
    dark: &'static str,
    default: Option<DefaultMode>,
}

impl DraftBirth {
    /// The birth gathered from the live session and the tee's truth —
    /// the window's own call at the swap-in and every arrival.
    pub(super) fn gather(
        state: &Session,
        glyphs: &'static crate::cli::glyphs::Glyphs,
        capacity: usize,
        default: Option<DefaultMode>,
    ) -> Self {
        Self {
            glyphs: crate::cli::glyphs::named_theme(glyphs),
            capacity,
            light: state.resolved_name(theme::Mode::Light),
            dark: state.resolved_name(theme::Mode::Dark),
            default,
        }
    }
}

/// The mode pick's move — the pane's live seat's word, the caller's
/// to land through the session's own doors ([`Session::pin_mode`],
/// [`Session::follow_system`]): the page never reaches past its own
/// struct.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ModeMove {
    Pin(theme::Mode),
    System,
}

impl ModeMove {
    /// The move's persistence word — the `theme.default` leaf the
    /// draft stamps (the save carries it) and the file's truth speaks.
    pub(super) fn leaf(self) -> crate::config::DefaultMode {
        match self {
            Self::Pin(theme::Mode::Light) => crate::config::DefaultMode::Light,
            Self::Pin(_) => crate::config::DefaultMode::Dark,
            Self::System => crate::config::DefaultMode::System,
        }
    }
}

/// The keys' own door: the page's key law, the session's hands the
/// caller keeps (the glass lands in the modal seat, the note prose
/// in the note, the pick's move through the session's doors).
pub(super) fn key(
    code: crossterm::event::KeyCode,
    state: &mut Session,
) -> (Option<Kind>, Option<String>, Option<ModeMove>) {
    state.setting.key(code, state.theme_mode)
}

mod render;
#[cfg(test)]
mod tests;
