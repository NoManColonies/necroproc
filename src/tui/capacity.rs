//! The ring-capacity knob: the flag > env > config layer chain that
//! sizes the window's logging ring before anything else runs.

use std::path::Path;

use crate::util::logging::DEFAULT_RING_CAPACITY;

/// The ceiling of the valid capacity range: a fat-fingered knob must not
/// eat the machine. Above it every layer falls through to the default.
const RING_CAPACITY_CEILING: usize = 1_000_000;

/// The ring capacity resolution — the same config-search
/// chain the glyph theme rides: the `--ring-capacity` flag >
/// `NECROPROC_RING_CAPACITY` env > the config's `ui.ring_capacity` >
/// [`DEFAULT_RING_CAPACITY`]. One validity rule covers every layer
/// (1..=[`RING_CAPACITY_CEILING`]): an out-of-range or unparsable value
/// skips THAT layer. The config layer is LENIENT like the glyphs peek —
/// a missing file, an unparsable config, or a bad value is a layer
/// absent, because a cosmetic knob never fails a window. (The flag
/// itself is typed, so clap still rejects non-numeric spellings.)
pub fn resolve_capacity(
    flag: Option<usize>,
    explicit_config: Option<&Path>,
    explicit_setting: Option<&Path>,
) -> usize {
    let env = std::env::var_os("NECROPROC_RING_CAPACITY")
        .map(|value| value.to_string_lossy().into_owned());
    let config = read_config_capacity(explicit_config, explicit_setting);
    pick(flag, env.as_deref(), config)
}

/// The pure chain the layers feed — the env string parses here so the
/// layers above [`pick`] stay uniform.
fn pick(flag: Option<usize>, env: Option<&str>, config: Option<usize>) -> usize {
    if let Some(capacity) = flag.filter(valid_capacity) {
        return capacity;
    }
    if let Some(capacity) = env.and_then(parse_capacity).filter(valid_capacity) {
        return capacity;
    }
    if let Some(capacity) = config.filter(valid_capacity) {
        return capacity;
    }
    DEFAULT_RING_CAPACITY
}

fn valid_capacity(capacity: &usize) -> bool {
    (1..=RING_CAPACITY_CEILING).contains(capacity)
}

fn parse_capacity(value: &str) -> Option<usize> {
    value.trim().parse().ok()
}

/// The config layer of [`resolve_capacity`]: the setting file
/// detected owns the knob (the detection law), the yaml's `[ui]` the
/// legacy read beneath — one layered read, any failure a layer
/// absent.
fn read_config_capacity(
    explicit_config: Option<&Path>,
    explicit_setting: Option<&Path>,
) -> Option<usize> {
    let setting = crate::config::setting::resolve(explicit_setting, explicit_config);
    crate::config::client::read_client_ring_capacity(&setting, explicit_config)
}

#[cfg(test)]
mod tests {
    use super::DEFAULT_RING_CAPACITY;
    use super::parse_capacity;
    use super::pick;

    #[test]
    fn the_capacity_layers_stack_flag_over_env_over_config() {
        // The law is the glyphs theme's: flag > env > config > default.
        assert_eq!(pick(Some(7), Some("5"), Some(9)), 7);
        assert_eq!(pick(None, Some("5"), Some(9)), 5);
        assert_eq!(pick(None, None, Some(9)), 9);
        assert_eq!(pick(None, None, None), DEFAULT_RING_CAPACITY);
    }

    #[test]
    fn an_invalid_layer_skips_to_the_next() {
        // One validity rule (1..=ceiling) covers every layer: zero, the
        // ceiling's breach, and unparsable spellings all drop THAT layer.
        assert_eq!(pick(Some(0), Some("5"), Some(9)), 5);
        assert_eq!(pick(Some(2_000_000), Some("5"), Some(9)), 5);
        assert_eq!(pick(Some(7), Some("garbage"), Some(9)), 7);
        assert_eq!(pick(Some(7), Some("0"), Some(9)), 7);
        assert_eq!(pick(None, Some("garbage"), Some(9)), 9);
        assert_eq!(pick(None, None, Some(0)), DEFAULT_RING_CAPACITY);
        assert_eq!(pick(None, Some(" 300 "), None), 300);
    }

    #[test]
    fn the_env_string_parses_with_room_to_breathe() {
        assert_eq!(parse_capacity("42"), Some(42));
        assert_eq!(
            parse_capacity(" 42 "),
            Some(42),
            "surrounding blanks forgiven"
        );
        assert_eq!(parse_capacity("forty-two"), None);
        assert_eq!(parse_capacity("-1"), None, "usize rejects the sign");
    }
}
