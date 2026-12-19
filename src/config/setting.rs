//! The client's own settings file: `necroproc-setting.toml` — the
//! yaml `[ui]` section's fields transplanted whole into their own
//! document (`glyphs`, `ring_capacity`, `skip_intro` at the top
//! level, the `[theme]` section beneath — the same field names, so
//! the migration is a mechanical move and no reader re-learns a
//! vocabulary). The file is the client's OWN: the daemon never reads
//! it, never validates it, never knows its name — the yaml stays the
//! daemon's grimoire, and the client's presentation preferences live
//! here, the future interactive settings page's write target. Both
//! files live in the same directory: the setting path rides the
//! config path's own resolution (the flag and the env forcing
//! outright, the config's sibling the inference).

use std::path::Path;
use std::path::PathBuf;
use std::sync::OnceLock;

use serde::Deserialize;
use snafu::prelude::*;

use crate::config::Ui;
use crate::error::config::ConfigError;
use crate::error::config::ParseSnafu;
use crate::error::config::ReadSnafu;

/// The client settings file's name — always a sibling of the config
/// the resolution found (the flag and the env are the exceptions the
/// user names outright).
pub const FILE_NAME: &str = "necroproc-setting.toml";

/// The env rung of the setting path's resolution — the same one-var,
/// one-meaning law the config's `NECROPROC_CONFIG` speaks.
pub const SETTING_ENV: &str = "NECROPROC_SETTING";

/// The written file's header — the file's purpose and the daemon
/// yaml's continued role, in the migration's own hand (a comment the
/// round-trip keeps: the reader never sees it, the writer always
/// leads with it).
const HEADER: &str = "# necroproc's client settings — the TUI's presentation preferences. \
The daemon\n# reads only necroproc.yaml; the yaml's ui section is ignored while this \
file exists.";

/// The setting path's resolution — the flag > the env > the
/// inference, over the config path the search already found: the
/// global `--setting` forces outright (forced wins wherever it
/// points), `NECROPROC_SETTING` names the file when the flag is
/// absent, and the config's sibling `necroproc-setting.toml` speaks
/// last ("both file live in the same directory").
pub fn resolve(explicit_setting: Option<&Path>, explicit_config: Option<&Path>) -> PathBuf {
    resolve_from(
        explicit_setting,
        std::env::var_os(SETTING_ENV).as_deref(),
        &crate::config::resolve_path(explicit_config),
    )
}

/// The pure core (unit-testable without the process env or the
/// search): the resolved CONFIG path comes in whole — the sibling
/// inference rides whatever leg produced it.
fn resolve_from(flag: Option<&Path>, env: Option<&std::ffi::OsStr>, config: &Path) -> PathBuf {
    if let Some(path) = flag {
        return path.to_path_buf();
    }
    // The env rung, the XDG convention's own shape: set and non-empty
    // is a pointing, the empty string reads as unset.
    if let Some(value) = env.filter(|value| !value.is_empty()) {
        return PathBuf::from(value);
    }
    config
        .parent()
        .map(|dir| dir.join(FILE_NAME))
        .unwrap_or_else(|| PathBuf::from(FILE_NAME))
}

/// The file's read: a missing file is the ordinary absence — silent,
/// the defaults serve. A PRESENT-but-unusable file (an unparsable
/// document, a read refusal) warns ONCE at boot — the client's own
/// file earns a louder silence than the yaml's peek leniency — and
/// reads defaults. The result is never cached: every reader looks
/// fresh (the file is hand-edited; the live ear is the next item's
/// own).
pub fn load(setting: &Path) -> Option<Ui> {
    match std::fs::read_to_string(setting) {
        Ok(text) => match toml::from_str::<Ui>(&text) {
            Ok(ui) => Some(ui),
            Err(error) => warn_unreadable(setting, &error.to_string()),
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => warn_unreadable(setting, &error.to_string()),
    }
}

/// The once-guarded warning: the first unusable sighting speaks on
/// the ordinary terminal (the reads happen before any window — the
/// window's stderr is the glass's own), the rest of the process's
/// reads stay quiet.
fn warn_unreadable(setting: &Path, why: &str) -> Option<Ui> {
    static WARNED: OnceLock<()> = OnceLock::new();
    if WARNED.set(()).is_ok() {
        anstream::eprintln!(
            "{}",
            crate::cli::style::Styles::STYLED.warn_line(format_args!(
                "{} reads no settings ({why}) — the defaults serve",
                setting.display()
            ))
        );
    }
    None
}

/// The document's text: the header comment, then the DTO serialized
/// whole — the set fields only (an unset option leaves no line), the
/// same names the yaml spoke.
pub fn render(ui: &Ui) -> String {
    let body = toml::to_string(ui).expect("the ui document always serializes");
    format!("{HEADER}\n{body}")
}

/// The migration offer's law: the yaml's `[ui]` present with at
/// least one field set, the setting file absent at its resolved
/// path. `Some` carries the values to transplant — the offer stands
/// until the file exists (a denial keeps it for the next boot).
pub fn migration_offer(setting: &Path, config: Option<&Path>) -> Option<Ui> {
    if setting.exists() {
        return None;
    }
    let yaml = crate::config::resolve_path(config);
    if !yaml.exists() {
        return None;
    }
    let ui = read_ui_section(&yaml).ok()??;
    (ui != Ui::default()).then_some(ui)
}

/// The yaml's `[ui]` section, typed — the migration's source read,
/// the client's own readership (a tiny peek: the rest of the
/// document is the daemon's catalog, not this reader's business).
/// An unparsable yaml is no offer — the section's truth is the typed
/// parse; a broken file migrates nothing.
fn read_ui_section(path: &Path) -> Result<Option<Ui>, ConfigError> {
    #[derive(Debug, Deserialize)]
    struct UiOnly {
        ui: Option<Ui>,
    }
    let text = std::fs::read_to_string(path).context(ReadSnafu {
        path: path.to_path_buf(),
    })?;
    let ui = yaml_serde::from_str::<UiOnly>(&text)
        .context(ParseSnafu {
            path: path.to_path_buf(),
        })?
        .ui;
    Ok(ui)
}

/// `config verify`'s teaching — the warning's words, naming the file
/// and the door: the yaml's `[ui]` sighting while the setting file
/// is absent is the reader's cue to open the TUI and accept the
/// migration prompt.
pub fn teaching() -> String {
    format!(
        "the yaml's ui section is legacy — open necroproc and accept the migration prompt; \
the settings move to {FILE_NAME}"
    )
}

#[cfg(test)]
mod tests {
    use super::FILE_NAME;
    use super::read_ui_section;
    use super::resolve_from;
    use std::path::Path;
    use std::path::PathBuf;

    /// A temp yaml for one test — the house's own peek-test shape:
    /// write, read, clean (the manual tail keeps the passing path
    /// harmless when the unwind guard is absent).
    fn yaml_with(body: &str, tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("necroproc-setting-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create the temp dir");
        let path = dir.join("necroproc.yaml");
        std::fs::write(&path, body).expect("write the yaml fixture");
        path
    }

    /// The sibling inference rides the config's own directory — the
    /// explicit leg here; the search's every other leg producing its
    /// own config path the same way (the search's order is the
    /// resolve's own tested law; the sibling rides whatever it
    /// produced).
    #[test]
    fn the_sibling_lives_beside_the_config() {
        assert_eq!(
            resolve_from(None, None, Path::new("/cfg/edge/necroproc.yaml")),
            PathBuf::from("/cfg/edge/necroproc-setting.toml")
        );
        // A bare local config's parent is the empty dir — the sibling
        // stays bare with it.
        assert_eq!(
            resolve_from(None, None, Path::new("necroproc.yaml")),
            PathBuf::from(FILE_NAME)
        );
    }

    /// The flag forces outright, the env beneath it, the sibling
    /// last; the empty env string reads as unset (the XDG rung's own
    /// convention).
    #[test]
    fn the_flag_then_env_then_sibling_stack() {
        let any = Path::new("/cfg/necroproc.yaml");
        assert_eq!(
            resolve_from(Some(Path::new("/forced/setting.toml")), None, any),
            PathBuf::from("/forced/setting.toml")
        );
        assert_eq!(
            resolve_from(None, Some("/env/setting.toml".as_ref()), any),
            PathBuf::from("/env/setting.toml")
        );
        assert_eq!(
            resolve_from(
                Some(Path::new("/forced/setting.toml")),
                Some("/env/setting.toml".as_ref()),
                any
            ),
            PathBuf::from("/forced/setting.toml"),
            "the flag wins wherever it points"
        );
        assert_eq!(
            resolve_from(None, Some("".as_ref()), any),
            PathBuf::from("/cfg/necroproc-setting.toml"),
            "the empty env reads as unset"
        );
    }

    /// The transplant's round-trip: the yaml `[ui]`'s values read
    /// whole, render to the document, and parse back field-identical
    /// — and the unset fields leave no line behind (the written file
    /// carries only what the yaml spoke).
    #[test]
    fn the_transplant_round_trips_field_identical() {
        let path = yaml_with(
            "ui:\n  glyphs: nerd-font\n  ring_capacity: 4321\n  skip_intro: true\n  theme:\n    default: light\n    light: dracular-light\n    dark: dracula\n",
            "round-trip",
        );
        let ui = read_ui_section(&path)
            .expect("read the section")
            .expect("the section is set");
        let text = super::render(&ui);
        assert!(text.starts_with('#'), "the header leads: {text:?}");
        assert!(text.contains("ring_capacity = 4321"), "{text:?}");
        assert!(text.contains("[theme]"), "{text:?}");

        let back: crate::config::Ui = toml::from_str(&text).expect("parse the document back");
        assert_eq!(ui.glyphs, back.glyphs);
        assert_eq!(ui.ring_capacity, back.ring_capacity);
        assert_eq!(ui.skip_intro, back.skip_intro);
        assert_eq!(ui.theme, back.theme);
        std::fs::remove_dir_all(path.parent().expect("the temp dir")).ok();
    }

    /// A section with nothing set renders the header alone — the
    /// written file would carry nothing but the comment (no such
    /// write happens: the offer's gate sits on an all-default
    /// section — nothing to migrate is no offer).
    #[test]
    fn an_all_default_section_renders_the_header_alone() {
        let path = yaml_with("ui: {}\n", "all-default");
        let ui = read_ui_section(&path)
            .expect("read the section")
            .expect("the section is present");
        assert_eq!(ui.glyphs, None);
        assert_eq!(super::render(&ui), format!("{}\n", super::HEADER));
        std::fs::remove_dir_all(path.parent().expect("the temp dir")).ok();
    }

    /// The teaching's words: the file named, the door named.
    #[test]
    fn the_teaching_names_the_file_and_the_door() {
        let words = super::teaching();
        assert!(words.contains(FILE_NAME), "{words:?}");
        assert!(words.contains("open necroproc"), "{words:?}");
        assert!(words.contains("migration prompt"), "{words:?}");
    }

    /// The offer's gate: the yaml's `[ui]` set while the file is
    /// absent — the offer stands; the file existing — the offer
    /// sits (a denial keeps it out of the next boot's way only by
    /// the file's own absence law: the file written, no prompt).
    #[test]
    fn the_offer_stands_while_the_file_is_absent_and_sits_once_it_exists() {
        let dir = std::env::temp_dir().join(format!("necroproc-offer-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create the temp dir");
        let yaml = dir.join("necroproc.yaml");
        std::fs::write(&yaml, "ui:\n  ring_capacity: 77\n").expect("write the legacy yaml");
        let setting = dir.join(FILE_NAME);

        let offered = super::migration_offer(&setting, Some(&yaml)).expect("the offer stands");
        assert_eq!(offered.ring_capacity, Some(77), "the values to transplant");

        std::fs::write(&setting, "ring_capacity = 77\n").expect("write the setting file");
        assert!(
            super::migration_offer(&setting, Some(&yaml)).is_none(),
            "the file exists — the offer sits"
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Nothing to move is no offer: an all-default section, and a
    /// yaml without the section at all.
    #[test]
    fn an_empty_section_is_no_offer() {
        let dir = std::env::temp_dir().join(format!("necroproc-nooffer-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create the temp dir");
        let yaml = dir.join("necroproc.yaml");
        let setting = dir.join(FILE_NAME);

        std::fs::write(&yaml, "ui: {}\n").expect("write the empty section");
        assert!(super::migration_offer(&setting, Some(&yaml)).is_none());

        std::fs::write(&yaml, "processes: []\n").expect("write the sectionless yaml");
        assert!(super::migration_offer(&setting, Some(&yaml)).is_none());
        std::fs::remove_dir_all(&dir).ok();
    }
}
