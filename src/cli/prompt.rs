//! Terminal prompts share one palette. Only the secret value needs
//! its own reader: it must live in wiping storage from the first key.

use std::fmt;
use std::io;
use std::io::Write;
use std::io::stderr;

use anstyle::AnsiColor;
use anstyle::Effects;
use anstyle::Style;
use crossterm::cursor::Hide;
use crossterm::cursor::Show;
use crossterm::event;
use crossterm::event::Event;
use crossterm::event::KeyCode;
use crossterm::event::KeyEvent;
use crossterm::event::KeyEventKind;
use crossterm::event::KeyModifiers;
use crossterm::terminal::disable_raw_mode;
use crossterm::terminal::enable_raw_mode;
use inquire::MultiSelect;
use inquire::ui::Attributes;
use inquire::ui::Color;
use inquire::ui::RenderConfig;
use inquire::ui::StyleSheet;
use zeroize::Zeroizing;

use super::style::Styles;

/// Legacy names can contain terminal controls. Only their display
/// changes; the selected name still addresses the original account.
pub(super) struct Shown(pub String);

impl fmt::Display for Shown {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.escape_debug().fmt(f)
    }
}

pub(super) fn original_order(matches: &mut [(usize, i64)]) {
    matches.sort_unstable_by_key(|&(index, _)| index);
}

// MultiSelect has no sorter hook. It sorts scores descending with
// an unstable sort, so give each matching row a unique rank.
pub(super) fn ordered_match(input: &str, name: &Shown, text: &str, index: usize) -> Option<i64> {
    (MultiSelect::DEFAULT_SCORER)(input, name, text, index).map(|_| -(index as i64))
}

/// Both glyph palettes use the same single-cell prompt tokens.
pub fn install() {
    let styles = match anstream::stderr().current_choice() {
        anstream::ColorChoice::Never => Styles::PLAIN,
        _ => Styles::STYLED,
    };
    inquire::set_global_render_config(chrome(styles));
}

fn role(style: Style) -> StyleSheet {
    let mut sheet = StyleSheet::empty();
    sheet.fg = match style.get_fg_color() {
        Some(anstyle::Color::Ansi(AnsiColor::Cyan)) => Some(Color::DarkCyan),
        Some(anstyle::Color::Ansi(AnsiColor::Red)) => Some(Color::DarkRed),
        // inquire exposes bold and italic only. Approximate the dim fact.
        _ if style.get_effects().contains(Effects::DIMMED) => Some(Color::DarkGrey),
        _ => None,
    };
    if style.get_effects().contains(Effects::BOLD) {
        sheet.att = Attributes::BOLD;
    }
    sheet
}

fn chrome(styles: Styles) -> RenderConfig<'static> {
    let mut config = RenderConfig::empty();
    let selected = role(styles.selected);
    config.answer = selected;
    config.selected_option = Some(selected);
    config.highlighted_option_prefix.style = selected;
    config.help_message = role(styles.fact);
    config.error_message.prefix.style = role(styles.error);
    config.error_message.message = role(styles.error);
    config
}

struct Raw;

impl Drop for Raw {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        let _ = crossterm::execute!(stderr(), Show);
        let _ = writeln!(stderr());
    }
}

#[derive(Debug, PartialEq)]
enum Step {
    Continue,
    Empty,
    Submit,
    Cancel,
    TooLong,
}

fn key(value: &mut Zeroizing<String>, key: KeyEvent) -> Step {
    if key.kind == KeyEventKind::Release {
        return Step::Continue;
    }
    match key.code {
        KeyCode::Esc => return Step::Cancel,
        KeyCode::Char('c' | 'C') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            return Step::Cancel;
        }
        KeyCode::Enter if value.is_empty() => return Step::Empty,
        KeyCode::Enter => return Step::Submit,
        KeyCode::Backspace => {
            value.pop();
        }
        KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
            // Reallocation would abandon the old bytes without wiping.
            if value.len() + c.len_utf8() > crate::secret::VAULT_LIMIT {
                return Step::TooLong;
            }
            value.push(c);
        }
        _ => {}
    }
    Step::Continue
}

pub(super) fn value(name: &str) -> io::Result<Zeroizing<String>> {
    let mut value = Zeroizing::new(String::with_capacity(crate::secret::VAULT_LIMIT));
    enable_raw_mode()?;
    let _raw = Raw;
    crossterm::execute!(stderr(), Hide)?;
    write!(stderr(), "a value for secret {name}: ")?;
    loop {
        let Event::Key(event) = event::read()? else {
            continue;
        };
        match key(&mut value, event) {
            Step::Continue => {}
            Step::Empty => write!(
                stderr(),
                "\r\nempty value, try again\r\na value for secret {name}: "
            )?,
            Step::Submit => return Ok(value),
            Step::Cancel => return Err(io::Error::other("cancelled")),
            Step::TooLong => return Err(io::Error::other("value exceeds the vault limit")),
        }
    }
}

#[cfg(test)]
mod tests {
    use unicode_width::UnicodeWidthStr;

    use super::*;

    #[test]
    fn legacy_names_escape_only_for_display() {
        let name = Shown("a\nb".into());
        assert_eq!(name.to_string(), "a\\nb");
        assert_eq!(name.0, "a\nb");
    }

    #[test]
    fn filtered_lists_preserve_input_order() {
        let mut rows = [(4, 0), (1, -3), (2, 10)];
        original_order(&mut rows);
        assert_eq!(rows, [(1, -3), (2, 10), (4, 0)]);
        let name = Shown("delta".into());
        assert_eq!(ordered_match("EL", &name, "delta", 3), Some(-3));
        assert_eq!(ordered_match("dt", &name, "delta", 3), None);
    }

    #[test]
    fn prompt_tokens_fit_both_palettes_and_follow_stderr() {
        let config = chrome(Styles::STYLED);
        for token in [
            config.prompt_prefix,
            config.answered_prompt_prefix,
            config.highlighted_option_prefix,
            config.unhighlighted_option_prefix,
            config.scroll_up_prefix,
            config.scroll_down_prefix,
            config.selected_checkbox,
            config.unselected_checkbox,
            config.canceled_prompt_indicator,
            config.error_message.prefix,
        ] {
            assert_eq!(token.content.width(), token.content.chars().count());
        }
        assert_eq!(
            config.error_message.prefix.style,
            StyleSheet::empty()
                .with_fg(Color::DarkRed)
                .with_attr(Attributes::BOLD)
        );
        assert!(chrome(Styles::PLAIN).error_message.prefix.style.is_empty());
    }

    #[test]
    fn hidden_input_edits_and_submits_only_nonempty_values() {
        let mut value = Zeroizing::new(String::with_capacity(crate::secret::VAULT_LIMIT));
        let press = |code| KeyEvent::new(code, KeyModifiers::NONE);
        assert_eq!(key(&mut value, press(KeyCode::Enter)), Step::Empty);
        key(&mut value, press(KeyCode::Char('a')));
        key(&mut value, press(KeyCode::Char('界')));
        key(&mut value, press(KeyCode::Backspace));
        assert_eq!(value.as_str(), "a");
        assert_eq!(key(&mut value, press(KeyCode::Enter)), Step::Submit);
        assert_eq!(key(&mut value, press(KeyCode::Esc)), Step::Cancel);
        assert_eq!(
            key(
                &mut value,
                KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL)
            ),
            Step::Cancel
        );
        value.extend(std::iter::repeat_n('a', crate::secret::VAULT_LIMIT - 2));
        assert_eq!(key(&mut value, press(KeyCode::Char('界'))), Step::TooLong);
        assert_eq!(value.len(), crate::secret::VAULT_LIMIT - 1);
    }
}
