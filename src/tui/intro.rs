//! The intro knob: the flag > config layer chain that decides whether
//! the window's boot stage paints the splash or the bare wash — one
//! bool, resolved once per process, handed to every window.

use std::path::Path;

/// The intro resolution — the same config-search chain the other
/// window knobs ride: the `--skip-intro` flag > the config's
/// `ui.skip_intro` > false. NO env twin (the splash's one env knob
/// stays `NECROPROC_SPLASH_DWELL`, the dwell's own). The config layer
/// is LENIENT like every cosmetic peek — a missing file, an
/// unparsable config, or a non-boolean is a layer absent, because a
/// presentation preference never fails a window.
pub fn resolve_intro(
    flag: bool,
    explicit_config: Option<&Path>,
    explicit_setting: Option<&Path>,
) -> bool {
    pick(
        flag,
        read_config_skip_intro(explicit_config, explicit_setting),
    )
}

/// The pure chain the layers feed — the flag is one-way (a config's
/// false never cancels it; only the config brings a skipped intro
/// back), and the absent layers fall to false: the splash is the
/// default sight.
fn pick(flag: bool, config: Option<bool>) -> bool {
    flag || config.unwrap_or(false)
}

/// The config layer of [`resolve_intro`]: the setting file detected
/// owns the knob (the detection law), the yaml's `[ui]` the legacy
/// read beneath — one layered read, any failure a layer absent.
fn read_config_skip_intro(
    explicit_config: Option<&Path>,
    explicit_setting: Option<&Path>,
) -> Option<bool> {
    let setting = crate::config::setting::resolve(explicit_setting, explicit_config);
    crate::config::client::read_client_skip_intro(&setting, explicit_config)
}

#[cfg(test)]
mod tests {
    use super::pick;

    #[test]
    fn the_intro_layers_stack_flag_over_config() {
        // The law: flag > config > false. The flag wins over the
        // config's false outright — it is one-way — and the config's
        // true stands alone; with neither, the splash is the sight.
        assert!(pick(true, Some(false)));
        assert!(pick(false, Some(true)));
        assert!(!pick(false, Some(false)));
        assert!(!pick(false, None));
    }
}
