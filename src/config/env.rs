//! Process env resolution (§10): env_file parsing + the pure layer merge.
//! The env_files themselves are re-read fresh at EVERY spawn attempt (the
//! phase 9 spawn path reads them, then calls [`resolve_env`]); this module
//! keeps the parsing and merging split as pure functions — unit-testable
//! without disk or process env (§14 conventions).

use std::collections::BTreeMap;
use std::io::Cursor;
use std::path::Path;

/// The four env layers with the file layers already parsed — exactly what
/// [`resolve_env`] merges. Built fresh at every spawn attempt; never cached.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ParsedEnvLayers {
    /// Process `env_file`, parsed.
    pub process_file: BTreeMap<String, String>,
    /// Process `env` map, carried over from the instruction.
    pub process_env: BTreeMap<String, String>,
    /// Preset `env_file`, parsed.
    pub preset_file: BTreeMap<String, String>,
    /// Preset `env` map, carried over from the instruction.
    pub preset_env: BTreeMap<String, String>,
}

/// Parse KEY=VALUE lines: `#` comments, blank lines, quotes, and `export`
/// prefixes all follow dotenvy semantics — the same parser the daemon's
/// `--env-file` seed uses (phase 7), so both file kinds behave identically.
/// Pure: reads the given text only, no disk, no process env.
pub fn parse_env_file(text: &str) -> Result<BTreeMap<String, String>, dotenvy::Error> {
    let mut map = BTreeMap::new();
    for entry in dotenvy::Iter::new(Cursor::new(text)) {
        let (key, value) = entry?;
        map.insert(key, value);
    }
    Ok(map)
}

/// Read + parse one env_file from disk. The spawn path's per-attempt step —
/// a file that vanished or broke after daemon start fails HERE, surfacing as
/// `Crashed(SpawnFailed)` (§10 / §8).
pub fn read_env_file(path: &Path) -> Result<BTreeMap<String, String>, dotenvy::Error> {
    let text = std::fs::read_to_string(path).map_err(dotenvy::Error::Io)?;
    parse_env_file(&text)
}

/// Merge the env layers per-key, lowest → highest precedence (§10):
///
/// 1. the daemon's inherited environment (base layer)
/// 2. process `env_file`
/// 3. process `env` map
/// 4. preset `env_file`
/// 5. preset `env` map
///
/// Pure — the spawn path calls this per attempt with freshly parsed files.
pub fn resolve_env(
    layers: &ParsedEnvLayers,
    daemon_env: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    let mut env = daemon_env.clone();
    let ParsedEnvLayers {
        process_file,
        process_env,
        preset_file,
        preset_env,
    } = layers;
    for (key, value) in process_file
        .iter()
        .chain(process_env)
        .chain(preset_file)
        .chain(preset_env)
    {
        env.insert(key.clone(), value.clone());
    }
    env
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_key_value_lines_with_comments_quotes_and_export() {
        let text = "\
# a comment line

PLAIN=1
export EXPORTED=2
QUOTED=\"hello world\"
SINGLE='single # not a comment'
# trailing comment ignored
";
        let map = parse_env_file(text).expect("parses");
        assert_eq!(map.get("PLAIN").map(String::as_str), Some("1"));
        assert_eq!(map.get("EXPORTED").map(String::as_str), Some("2"));
        assert_eq!(map.get("QUOTED").map(String::as_str), Some("hello world"));
        assert_eq!(
            map.get("SINGLE").map(String::as_str),
            Some("single # not a comment")
        );
        assert_eq!(map.len(), 4);
    }

    #[test]
    fn a_broken_line_is_an_error_with_the_offending_line() {
        let err = parse_env_file("GOOD=1\n= novalue\n").expect_err("empty key must fail");
        // dotenvy's index is the character offset within the offending line.
        assert!(matches!(err, dotenvy::Error::LineParse(_, _)), "{err:?}");
    }

    #[test]
    fn layers_merge_lowest_to_highest_per_the_plan() {
        // daemon < process_file < process_env < preset_file < preset_env
        let daemon = BTreeMap::from([
            ("A".to_string(), "daemon".to_string()),
            ("B".to_string(), "daemon".to_string()),
            ("C".to_string(), "daemon".to_string()),
            ("D".to_string(), "daemon".to_string()),
            ("E".to_string(), "daemon".to_string()),
        ]);
        let layers = ParsedEnvLayers {
            process_file: BTreeMap::from([
                ("A".to_string(), "process_file".to_string()),
                ("B".to_string(), "process_file".to_string()),
                ("C".to_string(), "process_file".to_string()),
            ]),
            process_env: BTreeMap::from([
                ("B".to_string(), "process_env".to_string()),
                ("C".to_string(), "process_env".to_string()),
                ("D".to_string(), "process_env".to_string()),
            ]),
            preset_file: BTreeMap::from([
                ("C".to_string(), "preset_file".to_string()),
                ("D".to_string(), "preset_file".to_string()),
                ("E".to_string(), "preset_file".to_string()),
            ]),
            preset_env: BTreeMap::from([
                ("E".to_string(), "preset_env".to_string()),
                ("F".to_string(), "preset_env".to_string()),
            ]),
        };

        let env = resolve_env(&layers, &daemon);
        assert_eq!(env.get("A").map(String::as_str), Some("process_file"));
        assert_eq!(env.get("B").map(String::as_str), Some("process_env"));
        assert_eq!(env.get("C").map(String::as_str), Some("preset_file"));
        assert_eq!(env.get("D").map(String::as_str), Some("preset_file"));
        assert_eq!(env.get("E").map(String::as_str), Some("preset_env"));
        assert_eq!(env.get("F").map(String::as_str), Some("preset_env"));
        assert_eq!(env.len(), 6);
    }

    #[test]
    fn empty_layers_pass_the_daemon_env_through_untouched() {
        let daemon = BTreeMap::from([("PATH".to_string(), "/usr/bin".to_string())]);
        let env = resolve_env(&ParsedEnvLayers::default(), &daemon);
        assert_eq!(env, daemon);
    }
}
