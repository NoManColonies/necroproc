//! Process env resolution: the `env` map (declaration-order pairs —
//! the sequential expansion's surface), env_file parsing, and the pure
//! layer merge. The env_files themselves are re-read fresh at EVERY
//! spawn attempt (the spawn path reads them, then calls
//! [`resolve_env`]); this module keeps the parsing and merging split as
//! pure functions — unit-testable without disk or process env.

use std::collections::BTreeMap;
use std::path::Path;

use schemars::Schema;
use schemars::SchemaGenerator;
use serde::Deserialize;
use serde::Serialize;
use serde::ser::SerializeMap;

/// The config's `env` map — DECLARATION-ORDER pairs. A plain map type
/// would sort (BTreeMap) and lose the YAML document order, which the
/// sequential expansion law (the shell-mimic ruling) needs: each value
/// expands against the agg as of its own position, so `DEF: "$ABC/456"`
/// resolves against ABC's value and `GHI: "$DEF/789"` against DEF's
/// EXPANDED one. Later duplicate keys overwrite earlier ones — the map
/// semantics today. Serializes (and schemas) as a plain string-valued
/// object: the config format is unchanged.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EnvMap(pub Vec<(String, String)>);

impl EnvMap {
    /// The pairs in declaration order.
    pub fn iter(&self) -> impl Iterator<Item = (&String, &String)> {
        self.0.iter().map(|(key, value)| (key, value))
    }

    /// Set (or overwrite) one pair, preserving position on overwrite.
    pub fn set(&mut self, key: &str, value: &str) {
        if let Some(slot) = self.0.iter_mut().find(|(k, _)| k == key) {
            slot.1 = value.to_string();
        } else {
            self.0.push((key.to_string(), value.to_string()));
        }
    }

    pub fn get(&self, key: &str) -> Option<&String> {
        self.0.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl<const N: usize> From<[(&str, &str); N]> for EnvMap {
    fn from(pairs: [(&str, &str); N]) -> Self {
        EnvMap(
            pairs
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        )
    }
}

impl FromIterator<(String, String)> for EnvMap {
    fn from_iter<I: IntoIterator<Item = (String, String)>>(pairs: I) -> Self {
        EnvMap(pairs.into_iter().collect())
    }
}

impl<'de> Deserialize<'de> for EnvMap {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor;
        impl<'de> serde::de::Visitor<'de> for Visitor {
            type Value = EnvMap;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a map of env var names to values")
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut access: A,
            ) -> Result<EnvMap, A::Error> {
                let mut pairs: Vec<(String, String)> = Vec::new();
                while let Some((key, value)) = access.next_entry::<String, String>()? {
                    if let Some(slot) = pairs.iter_mut().find(|(k, _)| k == &key) {
                        slot.1 = value;
                    } else {
                        pairs.push((key, value));
                    }
                }
                Ok(EnvMap(pairs))
            }
        }
        deserializer.deserialize_map(Visitor)
    }
}

impl Serialize for EnvMap {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.0.len()))?;
        for (key, value) in &self.0 {
            map.serialize_entry(key, value)?;
        }
        map.end()
    }
}

/// The `env` field's schema leaf — a plain string-valued object (the
/// declaration order is a parse-time fact, invisible to the config
/// format). `schema_with` fields keep their doc-comment descriptions.
pub fn schema_env_map(_gen: &mut SchemaGenerator) -> Schema {
    serde_json::from_value(serde_json::json!({
        "type": "object",
        "additionalProperties": {"type": "string"},
        "default": {}
    }))
    .expect("the env map leaf is a literal schema")
}

/// The four env layers with the file layers already parsed — exactly what
/// [`resolve_env`] merges. Built fresh at every spawn attempt; never cached.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ParsedEnvLayers {
    /// Process `env_file`, parsed.
    pub process_file: BTreeMap<String, String>,
    /// Process `env` map — the values already EXPANDED (the spawn
    /// path's sequential pass resolved them before merging).
    pub process_env: BTreeMap<String, String>,
    /// Preset `env_file`, parsed.
    pub preset_file: BTreeMap<String, String>,
    /// Preset `env` map — the values already EXPANDED.
    pub preset_env: BTreeMap<String, String>,
}

/// The env-file grammar's failures — OUR error, not dotenvy's. The
/// parser never substitutes: a malformed line is named by its 1-based
/// number, an unreadable file by its OS words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EnvFileError {
    /// The file could not be read from disk.
    Io(String),
    /// A line the grammar cannot speak, named by its 1-based number.
    Malformed { line: usize, text: String },
}

impl std::fmt::Display for EnvFileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(message) => write!(f, "could not be read: {message}"),
            Self::Malformed { line, text } => {
                write!(f, "line {line} is not KEY=VALUE: `{text}`")
            }
        }
    }
}

impl std::error::Error for EnvFileError {}

/// Parse KEY=VALUE lines — the same grammar the daemon's `--env-file`
/// seed uses, so both file kinds behave identically. Blank lines and
/// `# comment` lines are skipped; an optional `export ` prefix is
/// stripped; the key is the trimmed text before the FIRST `=`; the
/// value is trimmed, and a double- or single-quoted value loses its
/// quotes (double quotes decode the escapes — `\\`, `\n`, `\t`, `\r`,
/// `\"` — single quotes are literal), while an unquoted value strips a
/// trailing ` # comment`. Duplicate keys: the later value overwrites
/// the earlier, in place. Pairs stay in DECLARATION ORDER — the
/// sequential expansion walks them line by line.
///
/// VALUES ARE TAKEN RAW. dotenvy substituted against the daemon's
/// current env at parse time — a hidden input that ignored every
/// config layer and silently resolved unknown vars to EMPTY STRING.
/// The substitution is the sequential expansion's business alone.
/// Pure: reads the given text only, no disk, no process env.
pub fn parse_env_file(text: &str) -> Result<EnvMap, EnvFileError> {
    let mut map = EnvMap::default();
    for (index, raw_line) in text.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line
            .strip_prefix("export ")
            .map(str::trim_start)
            .unwrap_or(line);
        let Some((key, value)) = line.split_once('=') else {
            return Err(EnvFileError::Malformed {
                line: index + 1,
                text: raw_line.to_string(),
            });
        };
        let key = key.trim();
        if key.is_empty() {
            return Err(EnvFileError::Malformed {
                line: index + 1,
                text: raw_line.to_string(),
            });
        }
        map.set(key, &decode_value(value.trim()));
    }
    Ok(map)
}

/// One value's decode: quote forms and the unquoted inline comment.
/// Shared with the hook walk's env-bequest parser (the same value
/// grammar in both places — one decode, one law).
pub(crate) fn decode_value(value: &str) -> String {
    if let Some(rest) = value.strip_prefix('"') {
        if let Some(inner) = rest.strip_suffix('"') {
            return decode_escapes(inner);
        }
        return value.to_string();
    }
    if let Some(rest) = value.strip_prefix('\'') {
        if let Some(inner) = rest.strip_suffix('\'') {
            return inner.to_string();
        }
        return value.to_string();
    }
    match value.find(" #") {
        Some(at) => value[..at].trim_end().to_string(),
        None => value.to_string(),
    }
}

/// The double-quoted form's escape set (everything else passes
/// through, backslash included).
fn decode_escapes(inner: &str) -> String {
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('\\') => out.push('\\'),
            Some('"') => out.push('"'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

/// Read + parse one env_file from disk. The spawn path's per-attempt
/// step — a file that vanished or broke after daemon start fails HERE,
/// surfacing as `Crashed(SpawnFailed)`. The values come back RAW and
/// in line order: the caller (the sequential expansion) gives them
/// their meaning.
pub fn read_env_file(path: &Path) -> Result<EnvMap, EnvFileError> {
    let text = std::fs::read_to_string(path).map_err(|err| EnvFileError::Io(err.to_string()))?;
    parse_env_file(&text)
}

/// Merge the env layers per-key, lowest → highest precedence:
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
UNQUOTED=raw text # a trailing comment
ESCAPED=\"line\\nbroken\t\"
EQ==inside=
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
        assert_eq!(map.get("UNQUOTED").map(String::as_str), Some("raw text"));
        assert_eq!(
            map.get("ESCAPED").map(String::as_str),
            Some("line\nbroken\t")
        );
        assert_eq!(map.get("EQ").map(String::as_str), Some("=inside="));
        assert_eq!(map.iter().count(), 7);
        // DECLARATION ORDER survives: the file's lines walk in order.
        let keys: Vec<_> = map.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(
            keys,
            [
                "PLAIN", "EXPORTED", "QUOTED", "SINGLE", "UNQUOTED", "ESCAPED", "EQ"
            ]
        );
        // Later duplicates overwrite earlier ones, in place.
        let map = parse_env_file("A=1\nB=2\nA=3\n").expect("parses");
        assert_eq!(map.get("A").map(String::as_str), Some("3"));
        let keys: Vec<_> = map.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(keys, ["A", "B"], "the overwrite keeps the first position");
    }

    #[test]
    fn a_broken_line_is_an_error_with_the_offending_line() {
        let err = parse_env_file("GOOD=1\n= novalue\n").expect_err("empty key must fail");
        assert_eq!(
            err,
            EnvFileError::Malformed {
                line: 2,
                text: "= novalue".to_string()
            },
            "the 1-based line number names the offender"
        );
        assert_eq!(err.to_string(), "line 2 is not KEY=VALUE: `= novalue`");
        // A keyless line (no `=` at all) fails the same way.
        let err = parse_env_file("JUST_TEXT\n").expect_err("no = must fail");
        assert_eq!(
            err,
            EnvFileError::Malformed {
                line: 1,
                text: "JUST_TEXT".to_string()
            }
        );
    }

    #[test]
    fn values_are_taken_raw_the_substitution_is_not_the_parsers() {
        // THE LAW THIS PARSER EXISTS FOR: dotenvy substituted `$VAR`
        // against the daemon's current env AT PARSE TIME, silently
        // resolving unknown vars to EMPTY STRING. Raw means raw — the
        // sequential expansion gives the values their meaning later.
        let map = parse_env_file("HOME_REF=$HOME/logs\nCHAIN=$BASE/456\nUNKNOWN_REF=$NOPE/x\n")
            .expect("parses");
        assert_eq!(map.get("HOME_REF").map(String::as_str), Some("$HOME/logs"));
        assert_eq!(map.get("CHAIN").map(String::as_str), Some("$BASE/456"));
        assert_eq!(map.get("UNKNOWN_REF").map(String::as_str), Some("$NOPE/x"));
    }

    #[test]
    fn env_map_round_trips_in_declaration_order() {
        // The document order SURVIVES the parse — the sequential
        // expansion's foundation. A BTreeMap here would sort the keys
        // and break the shell-mimic law.
        let text = "APP: \"$APP_DIR/bin\"\nAPP_DIR: /opt\n";
        let map: EnvMap = yaml_serde::from_str(text).expect("the env map parses");
        let keys: Vec<_> = map.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(keys, ["APP", "APP_DIR"], "declaration order preserved");
        // Later duplicate keys overwrite earlier ones, in place.
        let text = "A: 1\nB: 2\nA: 3\n";
        let map: EnvMap = yaml_serde::from_str(text).expect("parses");
        assert_eq!(map.get("A").map(String::as_str), Some("3"));
        let keys: Vec<_> = map.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(keys, ["A", "B"], "the overwrite keeps the first position");
        // Serializes back as a plain object.
        let json = serde_json::to_value(&map).expect("serializes");
        assert_eq!(json, serde_json::json!({"A": "3", "B": "2"}));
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
