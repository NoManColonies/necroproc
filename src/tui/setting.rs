//! The setting page: the world's fourth landing screen — the client's
//! own settings file on a face, the door 147 built for opened. The
//! body edits a DRAFT (born from the setting file's values when the
//! file exists, else from the live resolved winners): the glyph face,
//! the ring capacity, the light and dark palettes, and the boot-skip
//! switch, each row its field's label and value, the whole block
//! centered both axes (the tree body's own law). The mode radios live
//! BESIDE the draft — the page's one live seat (light, dark and
//! system, the session's state the selection; the choice moves live,
//! session-only, the config never moving). NOTHING the draft holds
//! lands in the session until the save lands: `enter` opens the
//! confirm glass and the dispatch writes the file whole — the write
//! the page's only act, 148's ear taking the rest (the theme, the
//! glyphs and the ring apply live from the file's settle);
//! `r` opens the reset glass and restores the built-in defaults. The
//! theme rows breathe: a stepped palette previews LIVE while the
//! cursor stands on the row (the dialog's whole-frame machinery,
//! inherited), any departure restoring the session's face. The theme
//! dialog this page retires spoke one mode's roster; the page speaks
//! both — the spec its own law.

use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::style::Style;
use ratatui::text::Line;
use ratatui::text::Span;
use ratatui::widgets::Widget;

use crate::config::DefaultMode;
use crate::config::GlyphTheme;
use crate::config::Ui;
use crate::tui::capacity;
use crate::tui::hint::HintHit;
use crate::tui::hint::HintSink;
use crate::tui::hint::HintSurface;
use crate::tui::session::Session;
use crate::tui::theme;

use super::modal::ConfirmAction;
use super::modal::Kind;

/// The body's own hint legs — the widget footer's home (the user's
/// word, byte for byte). Enter ALWAYS means save — never the field's;
/// the legs speak the four verbs and nothing else.
const BODY_LEGS: [(&str, &str); 4] = [
    ("↑/↓", "select"),
    ("space", "interact"),
    ("r", "reset"),
    ("enter", "save"),
];

/// The rows' addresses — the draft's fields first (the user's order:
/// the glyph face, the ring, the palettes), the mode radios beside
/// them, the intro switch last.
const GLYPH_ROW: usize = 0;
const RING_ROW: usize = 1;
const LIGHT_ROW: usize = 2;
const DARK_ROW: usize = 3;
const MODE_LIGHT_ROW: usize = 4;
const MODE_DARK_ROW: usize = 5;
const MODE_SYSTEM_ROW: usize = 6;
const INTRO_ROW: usize = 7;
const ROW_COUNT: usize = 8;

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
    /// `None` everywhere else.
    pub(super) fn preview_palette(&self) -> Option<theme::Palette> {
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

    /// The walked row's seat — the tests' read.
    #[cfg(test)]
    pub(super) fn cursor(&self) -> usize {
        self.cursor
    }

    /// The page's walk: one step along the rows, WRAPPING both ends.
    /// A departure from an open edit validates it first (the walk
    /// leaves the field; the field closes).
    fn walk(&mut self, step: isize) -> Option<String> {
        let closed = self.close_edit();
        self.cursor = ((self.cursor as isize + step).rem_euclid(ROW_COUNT as isize)) as usize;
        closed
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

    /// THE INTERACT: space on the walked row — each field its own
    /// law. The glyph face steps the roster; the capacity opens its
    /// edit (the caret in the seat); the palettes step their mode's
    /// roster (the breath rides the render); the radios return the
    /// session's move (the page's one live seat — the CALLER applies
    /// it through the session's own doors, the page never reaching
    /// past its own struct); the intro toggles the draft. Enter is
    /// NEVER a field's: the key arm routes it to the save before
    /// this sees it.
    fn interact(&mut self) -> (Option<String>, Option<ModeMove>) {
        match self.cursor {
            GLYPH_ROW => {
                let index = GLYPH_FACES
                    .iter()
                    .position(|(_, theme)| *theme == self.draft.glyphs)
                    .unwrap_or(0);
                self.draft.glyphs = GLYPH_FACES[(index + 1) % GLYPH_FACES.len()].1;
                (None, None)
            }
            RING_ROW => {
                if self.edit.is_none() {
                    self.edit = Some(self.draft.ring_capacity.to_string());
                    (None, None)
                } else {
                    (self.close_edit(), None)
                }
            }
            LIGHT_ROW => {
                self.draft.light = step_name(theme::Mode::Light, self.draft.light);
                (None, None)
            }
            DARK_ROW => {
                self.draft.dark = step_name(theme::Mode::Dark, self.draft.dark);
                (None, None)
            }
            MODE_LIGHT_ROW => (None, Some(ModeMove::Pin(theme::Mode::Light))),
            MODE_DARK_ROW => (None, Some(ModeMove::Pin(theme::Mode::Dark))),
            MODE_SYSTEM_ROW => (None, Some(ModeMove::System)),
            INTRO_ROW => {
                self.draft.skip_intro = !self.draft.skip_intro;
                (None, None)
            }
            _ => (None, None),
        }
    }

    /// The page's keys — the arm's whole law in one method: the walk
    /// (the arrows, their un-advertised twins), space's interact, `r`
    /// the reset glass, enter the save glass (ALWAYS the save —
    /// a standing edit closes validated first: the save names the
    /// draft whole, and the edit is a field's own departure). The
    /// glass, when one rises, the note prose, when one speaks, and
    /// the radio's move, when one fires — the caller's three lands.
    pub(super) fn key(
        &mut self,
        code: crossterm::event::KeyCode,
    ) -> (Option<Kind>, Option<String>, Option<ModeMove>) {
        match code {
            crossterm::event::KeyCode::Up | crossterm::event::KeyCode::Char('k') => {
                (None, self.walk(-1), None)
            }
            crossterm::event::KeyCode::Down | crossterm::event::KeyCode::Char('j') => {
                (None, self.walk(1), None)
            }
            crossterm::event::KeyCode::Char(' ') => {
                let (prose, r#move) = self.interact();
                (None, prose, r#move)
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
                // THE SAVE, ALWAYS: the field's edit closes (a
                // departure is a departure), the glass rises.
                let note = self.close_edit();
                (Some(self.save_glass()), note, None)
            }
            crossterm::event::KeyCode::Char('r') => (Some(self.reset_glass()), None, None),
            _ => (None, None, None),
        }
    }

    /// The page's body over the content area: THE CENTERED BLOCK
    /// first (the tree body's own law — half the horizontal slack
    /// around the block's widest row, half the vertical air above the
    /// first row when everything fits; an overflowing block clamps to
    /// the top), then the top rule (the title), the bottom rule (the
    /// widget's own hint legs), the draft's rows — each its field's
    /// label and value, the walked row speaking its seat visibly (the
    /// caret idiom the choosers speak: the yellow `>` in the gutter).
    /// The theme rows breathe through the caller's palette (the
    /// breath installed whole-frame before this render runs). The
    /// rows' click rects land in the caller's registry — the click IS
    /// the walk's seat plus the interact on the row it chose. The
    /// mode state rides in as the copy it is: the radios' truth read,
    /// never written (the live seat's movers are the key arm's law).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render(
        &mut self,
        buf: &mut ratatui::buffer::Buffer,
        area: Rect,
        theme_mode: theme::ModeState,
        hint_hover: Option<(HintSurface, usize)>,
        row_hover: Option<usize>,
        modal_up: bool,
        hits: &mut Vec<(Rect, HintHit)>,
        row_hits: &mut Vec<(Rect, usize)>,
    ) {
        let top_row = Rect { height: 1, ..area };
        let top = crate::tui::monitor::top_border(Some(&[Span::raw(TITLE.to_owned())]), area.width);
        ratatui::widgets::Paragraph::new(top).render(top_row, buf);
        let bottom_row = Rect {
            y: area.y.saturating_add(area.height.saturating_sub(1)),
            height: 1,
            ..area
        };
        let mut sink = HintSink::new(HintSurface::SettingRule, hint_hover, modal_up, hits);
        let hover = sink.hovered();
        let bottom = crate::tui::monitor::bottom_border(
            Some(&crate::tui::hint::compose(&BODY_LEGS, hover)),
            0,
            area.width,
        );
        ratatui::widgets::Paragraph::new(bottom).render(bottom_row, buf);
        // THE WIDGET RULE'S TARGETS: the left slot's legs — behind
        // `─══` (the cap, the pair, the air: offset 4, the rule's own
        // chrome). The page has no scroll seat (the block centers or
        // clamps), so the rule's right slot stays bare.
        let budget = area.width.saturating_sub(10);
        sink.row(&BODY_LEGS, area.x + 4, bottom_row.y, budget, false);

        let body = Rect {
            x: area.x,
            y: area.y.saturating_add(1),
            width: area.width,
            height: area.height.saturating_sub(2),
        };
        // THE BLOCK'S ROWS, composed fresh each frame — the draft's
        // truth (the edit's buffer speaking the capacity while the
        // caret stands there), the radios the session's state —
        // then the CENTERING (the tree body's own law): half the
        // horizontal slack around the block's widest row, half the
        // vertical air above the first row when everything fits; an
        // overflowing block clamps to the top (no air, no pad).
        let raw: Vec<Line<'static>> = (0..ROW_COUNT)
            .map(|index| self.row(index, theme_mode, row_hover))
            .collect();
        let widest = raw.iter().map(|row| row.width()).max().unwrap_or(0);
        let pad = (body.width as usize).saturating_sub(widest) / 2;
        let air = (body.height as usize).saturating_sub(raw.len()) / 2;
        let indent = " ".repeat(pad);
        let mut view: Vec<Line<'static>> = vec![Line::from(String::new()); air];
        view.extend(raw.into_iter().map(|row| {
            let mut indented = vec![Span::raw(indent.clone())];
            indented.extend(row.spans);
            Line::from(indented)
        }));
        ratatui::widgets::Paragraph::new(view).render(body, buf);

        // THE SEATS: the walked row's rect — the row's own cells at
        // its painted address (the block's origin: the pad left, the
        // air above) — recorded for the click's routing (the
        // strip_hits law: the geometry settles at the render, the one
        // site that always runs).
        row_hits.clear();
        for index in 0..ROW_COUNT {
            let y = body.y + air as u16 + index as u16;
            if y >= body.y + body.height {
                break;
            }
            row_hits.push((
                Rect {
                    x: body.x,
                    y,
                    width: body.width,
                    height: 1,
                },
                index,
            ));
        }
    }

    /// One row's line — the label and the value, the walked row's
    /// caret gutter (the choosers' idiom: the yellow `>` where the
    /// cursor stands), the hovered row bolded (the mouse's sight).
    /// The radios read the session's STATE (the live seat); the
    /// capacity's value is the edit's buffer while the caret stands
    /// in it; every other value the draft's.
    fn row(
        &self,
        index: usize,
        theme_mode: theme::ModeState,
        hovered: Option<usize>,
    ) -> Line<'static> {
        let walked = index == self.cursor;
        let mut spans: Vec<Span<'static>> = Vec::new();
        if walked {
            spans.push(Span::styled("> ", Style::new().fg(theme::caret())));
        } else {
            spans.push(Span::raw("  "));
        }
        let (label, value) = match index {
            GLYPH_ROW => (
                "glyphs",
                GLYPH_FACES
                    .iter()
                    .find(|(_, theme)| *theme == self.draft.glyphs)
                    .map(|(spoken, _)| (*spoken).to_owned())
                    .unwrap_or_else(|| String::from("ascii")),
            ),
            RING_ROW => (
                "ring capacity",
                self.edit
                    .clone()
                    .unwrap_or_else(|| self.draft.ring_capacity.to_string()),
            ),
            LIGHT_ROW => ("theme light", self.draft.light.to_owned()),
            DARK_ROW => ("theme dark", self.draft.dark.to_owned()),
            MODE_LIGHT_ROW => ("mode light", radio(theme_mode == theme::ModeState::Light)),
            MODE_DARK_ROW => ("mode dark", radio(theme_mode == theme::ModeState::Dark)),
            MODE_SYSTEM_ROW => (
                "mode system",
                radio(matches!(theme_mode, theme::ModeState::System(_))),
            ),
            _ => (
                "skip intro",
                if self.draft.skip_intro {
                    String::from("[x]")
                } else {
                    String::from("[ ]")
                },
            ),
        };
        // THE LABEL dim, the value in the plain face — the hint
        // template's own voices; the hovered row bolds whole (the
        // dialogs' hover law, the row's own cells).
        let mut label_face = Style::new().add_modifier(Modifier::DIM);
        let mut value_face = Style::new();
        if hovered == Some(index) {
            label_face = label_face.add_modifier(Modifier::BOLD);
            value_face = value_face.add_modifier(Modifier::BOLD);
        }
        spans.push(Span::styled(format!("{label}: "), label_face));
        spans.push(Span::styled(value, value_face));
        Line::from(spans)
    }

    /// A row click's whole law — the walk's seat plus the interact on
    /// the row it chose (the filter boxes' own shape: the click IS
    /// the space on the row it chose). A standing edit validates
    /// FIRST (the click is a departure from the field it leaves).
    pub(super) fn click_row(&mut self, index: usize) -> (Option<String>, Option<ModeMove>) {
        let note = self.close_edit();
        self.cursor = index;
        let (interacted, r#move) = self.interact();
        (note.or(interacted), r#move)
    }
}

/// The radio's voice — the filled disk while selected, the hollow
/// while not (the lifecycle glyphs' own pair, one trailing blank
/// riding).
fn radio(selected: bool) -> String {
    if selected {
        String::from("●")
    } else {
        String::from("○")
    }
}

/// The page's title — the top rule's word.
const TITLE: &str = " setting ";

/// A roster step: the spoken name's next stop, WRAPPING both ends —
/// the dialog's own walk, one palette per press.
fn step_name(mode: theme::Mode, spoken: &str) -> &'static str {
    let roster = theme::roster_names(mode);
    let index = roster
        .iter()
        .position(|known| *known == spoken)
        .unwrap_or(0);
    roster[(index + 1) % roster.len()]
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

/// The mode radio's move — the page's live seat's word, the caller's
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
/// in the note, the radio's move through the session's doors).
pub(super) fn key(
    code: crossterm::event::KeyCode,
    state: &mut Session,
) -> (Option<Kind>, Option<String>, Option<ModeMove>) {
    state.setting.key(code)
}

#[cfg(test)]
mod tests;
