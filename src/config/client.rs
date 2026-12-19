//! The client's narrow config read: discovery of the daemon's
//! socket, and the client's own presentation preference (the glyph
//! theme) — nothing more. The plan's ownership rule ("clients never read
//! the YAML") is about the CATALOG — names, presets, geometry stay
//! server-owned so hot-reload remains a pure server concern — but the
//! socket is the connection bootstrap: if only the daemon knows where it
//! listens, a custom `server.socket` makes the daemon invisible and
//! auto-summon raises a second daemon. So the client resolves the config
//! FILE with the same search order as the boot, reads ONLY the
//! `server.socket` field (discovery, strict — an unparsable file fails
//! the verb) and the `ui.glyphs` field (presentation, the client's own
//! look), and layers each through the crate's env > YAML > default chain
//! — one resolution law, two narrow readers, no drift.
//!
//! What the client does NOT read: processes, presets, geometry — a
//! config that parses but declares nothing usable for discovery still
//! yields a socket; a config that fails to PARSE fails the client too
//! (the daemon it is looking for cannot have booted from garbage).

use std::path::Path;
use std::path::PathBuf;

use serde::Deserialize;
use snafu::prelude::*;

use crate::config::GlyphTheme;
use crate::config::UiTheme;
use crate::error::config::ConfigError;
use crate::error::config::ParseSnafu;
use crate::error::config::ReadSnafu;
use crate::util::paths;

use super::config_anchor;
use super::resolve_path;
use super::server_env::layer_socket;

/// Where a client verb connects, and which config file owns that answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClientTarget {
    /// The socket to probe — layered exactly as the daemon binds it.
    pub socket: PathBuf,
    /// The config file the answer came from (`None` when no file exists
    /// anywhere in the config search and everything is defaults). Handed to
    /// any auto-summon so the raised daemon reads the very same file.
    pub config: Option<PathBuf>,
}

/// Resolve where the daemon listens. `explicit` is a client verb's
/// `--config` flag: when set, it IS the config (daemon parity) — the
/// socket comes from that file alone, the found file rides every
/// summon, and an unreadable file fails the verb exactly as
/// `daemon --config` fails the boot. When absent, the config search runs
/// (`./necroproc.yaml` → XDG).
pub fn resolve_client_target(explicit: Option<&Path>) -> Result<ClientTarget, ConfigError> {
    let path = resolve_path(explicit);
    let home = paths::home_dir();
    // The env layer, read exactly as envy reads it for the boot: one
    // var, one meaning — where the daemon listens.
    let env_socket = std::env::var_os("NECROPROC_SOCKET").map(PathBuf::from);
    let found = path.exists();
    let yaml_socket = if found || explicit.is_some() {
        read_socket(&path)?
    } else {
        None
    };
    let anchor = config_anchor(&path)?;
    Ok(target_from(
        env_socket,
        yaml_socket,
        &anchor,
        &home,
        found.then_some(path),
    ))
}

/// The pure core (unit-testable without the process env or the fs): the
/// shared socket layering over whatever the file search produced.
fn target_from(
    env_socket: Option<PathBuf>,
    yaml_socket: Option<PathBuf>,
    anchor: &Path,
    home: &Path,
    config: Option<PathBuf>,
) -> ClientTarget {
    ClientTarget {
        socket: layer_socket(env_socket, yaml_socket, anchor, home),
        config,
    }
}

/// The `server.socket`, `ui.glyphs`, `ui.ring_capacity`, and
/// `ui.skip_intro` fields and nothing else — the client's entire config
/// readership. Deliberately
/// NOT `deny_unknown_fields`: a rich, valid config must be peekable
/// without the client learning its catalog.
#[derive(Debug, Deserialize)]
struct ClientPeek {
    server: Option<ServerPeek>,
    ui: Option<UiPeek>,
    integration: Option<IntegrationPeek>,
}

#[derive(Debug, Deserialize)]
struct ServerPeek {
    socket: Option<PathBuf>,
}

#[derive(Debug, Deserialize)]
struct UiPeek {
    glyphs: Option<GlyphTheme>,
    ring_capacity: Option<usize>,
    skip_intro: Option<bool>,
    theme: Option<UiTheme>,
}

#[derive(Debug, Deserialize)]
struct IntegrationPeek {
    herdr: Option<HerdrPeek>,
}

#[derive(Debug, Deserialize)]
struct HerdrPeek {
    enabled: Option<bool>,
    app: Option<HerdrAppPeek>,
}

#[derive(Debug, Deserialize)]
struct HerdrAppPeek {
    enabled: Option<bool>,
}

fn peek(path: &Path) -> Result<ClientPeek, ConfigError> {
    let text = std::fs::read_to_string(path).context(ReadSnafu {
        path: path.to_path_buf(),
    })?;
    yaml_serde::from_str(&text).context(ParseSnafu {
        path: path.to_path_buf(),
    })
}

/// The `server.socket` field — the discovery half of the readership.
fn read_socket(path: &Path) -> Result<Option<PathBuf>, ConfigError> {
    Ok(peek(path)?.server.and_then(|server| server.socket))
}

/// The `ui.glyphs` field — the presentation half. The same parse
/// rules as the daemon's DTO (no value drift); the theme resolver treats
/// a peek error as "layer absent" — cosmetic preference, never worth
/// failing a verb over.
pub fn read_ui_glyphs(path: &Path) -> Result<Option<GlyphTheme>, ConfigError> {
    Ok(peek(path)?.ui.and_then(|ui| ui.glyphs))
}

/// The `ui.ring_capacity` field — the TUI logging window's knob. Same
/// parse rules, same "peek error is layer absent"
/// leniency as the glyphs field above.
pub fn read_ui_ring_capacity(path: &Path) -> Result<Option<usize>, ConfigError> {
    Ok(peek(path)?.ui.and_then(|ui| ui.ring_capacity))
}

/// The `ui.skip_intro` field — the boot splash's switch. Same parse
/// rules, same "peek error is layer absent" leniency as the glyphs
/// field above.
pub fn read_ui_skip_intro(path: &Path) -> Result<Option<bool>, ConfigError> {
    Ok(peek(path)?.ui.and_then(|ui| ui.skip_intro))
}

/// The `ui.theme` section — the boot's mode source (`default`) and the
/// per-mode theme names. Same parse rules, same "peek error is layer
/// absent" leniency as the `ui` fields above: the TUI's boot
/// resolution treats an unreadable layer as no section, an unknown
/// enum value (a `default` off the chain or a name off the theme
/// roster) fails the layer whole and reads absent — the `ui.glyphs`
/// two-face law — and the mode's default serves (a cosmetic
/// preference never fails a boot).
pub fn read_ui_theme(path: &Path) -> Result<Option<UiTheme>, ConfigError> {
    Ok(peek(path)?.ui.and_then(|ui| ui.theme))
}

/// The `integration.herdr.enabled` field — the Herdr integration's
/// switch. Same parse rules, same "peek error is layer absent"
/// leniency as the `ui` fields above: a poll-time reader treats an
/// unreadable layer as disabled, never worth failing a window over.
pub fn read_integration_herdr_enabled(path: &Path) -> Result<Option<bool>, ConfigError> {
    Ok(peek(path)?
        .integration
        .and_then(|integration| integration.herdr)
        .and_then(|herdr| herdr.enabled))
}

/// The `integration.herdr.app.enabled` field — the Herdr App door's
/// switch. Same parse rules, same "peek error is layer absent"
/// leniency as the `enabled` field above: a poll-time reader treats
/// an unreadable layer as disabled, never worth failing a window
/// over.
pub fn read_integration_herdr_app_enabled(path: &Path) -> Result<Option<bool>, ConfigError> {
    Ok(peek(path)?
        .integration
        .and_then(|integration| integration.herdr)
        .and_then(|herdr| herdr.app)
        .and_then(|app| app.enabled))
}

#[cfg(test)]
mod tests {
    use super::read_socket;
    use super::target_from;
    use std::path::Path;
    use std::path::PathBuf;

    fn target(
        env: Option<&str>,
        yaml: Option<&str>,
        anchor: &Path,
        config: bool,
    ) -> super::ClientTarget {
        target_from(
            env.map(PathBuf::from),
            yaml.map(PathBuf::from),
            anchor,
            Path::new("/home/user"),
            config.then(|| PathBuf::from("/cfg/necroproc.yaml")),
        )
    }

    #[test]
    fn no_layers_land_on_the_home_anchored_default() {
        let resolved = target(None, None, Path::new("/cfg"), false);
        assert_eq!(
            resolved.socket,
            Path::new("/home/user/.necroproc/daemon.sock")
        );
        assert_eq!(resolved.config, None, "no file, nothing to summon with");
    }

    #[test]
    fn env_beats_yaml_beats_default() {
        let anchored = target(
            Some("/tmp/env.sock"),
            Some("run/yaml.sock"),
            Path::new("/cfg"),
            true,
        );
        assert_eq!(anchored.socket, Path::new("/tmp/env.sock"));
        assert_eq!(
            anchored.config,
            Some(PathBuf::from("/cfg/necroproc.yaml")),
            "the found file rides to the summon"
        );

        let from_yaml = target(None, Some("run/yaml.sock"), Path::new("/cfg"), true);
        assert_eq!(
            from_yaml.socket,
            Path::new("/cfg/run/yaml.sock"),
            "relative sockets anchor at the config dir"
        );
    }

    #[test]
    fn an_explicit_config_is_the_whole_search() {
        let dir = std::env::temp_dir().join(format!("necroproc-explicit-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create the temp dir");
        let path = dir.join("pinned.yaml");
        std::fs::write(
            &path,
            "server:\n  socket: /tmp/flagged.sock\n\nprocesses: []\n",
        )
        .expect("write the config");

        let resolved = super::resolve_client_target(Some(&path)).expect("explicit config resolves");
        assert_eq!(resolved.socket, Path::new("/tmp/flagged.sock"));
        assert_eq!(
            resolved.config,
            Some(path),
            "the flagged file rides to the summon"
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn an_unreadable_explicit_config_fails_like_the_daemon_boot() {
        let missing =
            std::env::temp_dir().join(format!("necroproc-missing-{}.yaml", std::process::id()));
        let err =
            super::resolve_client_target(Some(&missing)).expect_err("missing explicit config");
        assert!(
            matches!(err, crate::error::config::ConfigError::Read { .. }),
            "{err:?}"
        );
    }

    #[test]
    fn the_socket_peek_reads_one_field_of_a_rich_config() {
        let dir = std::env::temp_dir().join(format!("necroproc-peek-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create the temp dir");
        let path = dir.join("necroproc.yaml");
        std::fs::write(
            &path,
            "server:\n  socket: /tmp/peeked.sock\n  rows: 48\n\nprocesses:\n  - name: web\n    cmd: /bin/true\n",
        )
        .expect("write the config");
        let socket = read_socket(&path).expect("peek a valid config");
        assert_eq!(socket, Some(PathBuf::from("/tmp/peeked.sock")));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_config_without_a_socket_section_peeks_to_none() {
        let dir = std::env::temp_dir().join(format!("necroproc-peek-empty-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create the temp dir");
        let path = dir.join("necroproc.yaml");
        std::fs::write(&path, "processes: []\n").expect("write the config");
        let socket = read_socket(&path).expect("peek a valid config");
        assert_eq!(socket, None);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn the_ui_glyphs_peek_reads_the_presentation_field() {
        let dir = std::env::temp_dir().join(format!("necroproc-peek-ui-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create the temp dir");
        let path = dir.join("necroproc.yaml");
        std::fs::write(
            &path,
            "server:\n  socket: /tmp/peeked.sock\nui:\n  glyphs: nerd-font\n\nprocesses: []\n",
        )
        .expect("write the config");
        assert_eq!(
            super::read_ui_glyphs(&path).expect("peek a valid config"),
            Some(crate::config::GlyphTheme::NerdFont)
        );

        // No ui section: the layer is simply absent.
        std::fs::write(&path, "processes: []\n").expect("write the config");
        assert_eq!(super::read_ui_glyphs(&path).expect("peek"), None);

        // An invalid value fails the parse — the same vocabulary the
        // daemon validates, so config and clients never drift.
        std::fs::write(&path, "ui:\n  glyphs: emoji\n").expect("write the config");
        assert!(super::read_ui_glyphs(&path).is_err(), "invalid value");

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn the_ui_ring_capacity_peek_reads_the_window_knob() {
        let dir = std::env::temp_dir().join(format!("necroproc-peek-ring-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create the temp dir");
        let path = dir.join("necroproc.yaml");
        std::fs::write(
            &path,
            "server:\n  socket: /tmp/peeked.sock\nui:\n  ring_capacity: 2000\n\nprocesses: []\n",
        )
        .expect("write the config");
        assert_eq!(
            super::read_ui_ring_capacity(&path).expect("peek a valid config"),
            Some(2000)
        );

        // No ui section: the layer is simply absent.
        std::fs::write(&path, "processes: []\n").expect("write the config");
        assert_eq!(super::read_ui_ring_capacity(&path).expect("peek"), None);

        // A non-numeric value fails the parse — the range check is NOT
        // the peek's business: `0` parses fine here and the TUI's
        // resolution drops it as a layer (the daemon's own validation
        // enforces the catalog, not the client's cosmetics).
        std::fs::write(&path, "ui:\n  ring_capacity: later\n").expect("write the config");
        assert!(
            super::read_ui_ring_capacity(&path).is_err(),
            "invalid value"
        );

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn the_ui_skip_intro_peek_reads_the_splash_switch() {
        let dir = std::env::temp_dir().join(format!("necroproc-peek-intro-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create the temp dir");
        let path = dir.join("necroproc.yaml");
        std::fs::write(
            &path,
            "server:\n  socket: /tmp/peeked.sock\nui:\n  skip_intro: true\n\nprocesses: []\n",
        )
        .expect("write the config");
        assert_eq!(
            super::read_ui_skip_intro(&path).expect("peek a valid config"),
            Some(true)
        );

        // No ui section: the layer is simply absent.
        std::fs::write(&path, "processes: []\n").expect("write the config");
        assert_eq!(super::read_ui_skip_intro(&path).expect("peek"), None);

        // A non-boolean value fails the parse — the resolution above
        // treats it as a layer absent (a cosmetic preference never
        // fails a window).
        std::fs::write(&path, "ui:\n  skip_intro: later\n").expect("write the config");
        assert!(super::read_ui_skip_intro(&path).is_err(), "invalid value");

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn the_ui_theme_peek_reads_the_mode_section() {
        let dir = std::env::temp_dir().join(format!("necroproc-peek-theme-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create the temp dir");
        let path = dir.join("necroproc.yaml");
        std::fs::write(
            &path,
            "server:\n  socket: /tmp/peeked.sock\nui:\n  theme:\n    light: dracular-light\n    dark: dracula\n\nprocesses: []\n",
        )
        .expect("write the config");
        let theme = super::read_ui_theme(&path).expect("peek a valid config");
        assert_eq!(
            theme.as_ref().and_then(|theme| theme.light.as_deref()),
            Some("dracular-light")
        );
        assert_eq!(
            theme.as_ref().and_then(|theme| theme.dark.as_deref()),
            Some("dracula")
        );

        // No ui section: the layer is simply absent.
        std::fs::write(&path, "processes: []\n").expect("write the config");
        assert!(
            super::read_ui_theme(&path).expect("peek").is_none(),
            "the layer absent reads none"
        );

        // An unknown leaf under the section fails the parse — the
        // same structure the daemon validates (the VALUES are
        // free strings; the roster's leniency is the resolver's,
        // never the parse's).
        std::fs::write(
            &path,
            "ui:\n  theme:\n    light: dracular-light\n    mood: grumpy\n",
        )
        .expect("write the config");
        assert!(super::read_ui_theme(&path).is_err(), "unknown leaf");

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn garbage_fails_the_peek() {
        let dir = std::env::temp_dir().join(format!("necroproc-peek-bad-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create the temp dir");
        let path = dir.join("necroproc.yaml");
        std::fs::write(&path, "\tserver: [unclosed").expect("write the garbage");
        assert!(
            read_socket(&path).is_err(),
            "unparsable yaml fails the client"
        );
        std::fs::remove_dir_all(&dir).ok();
    }
}
