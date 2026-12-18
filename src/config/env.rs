//! Process env resolution: the `env` map (declaration-order pairs —
//! the sequential expansion's surface), env_file parsing, the
//! `env_files` entry (a path or a `{path, optional, prefix}` spec),
//! and the pure layer merge. The env_files themselves are re-read
//! fresh at EVERY spawn attempt (the spawn path reads them, then
//! calls [`resolve_env`]); this module keeps the parsing and merging
//! split as pure functions — unit-testable without disk or process
//! env.

use std::collections::BTreeMap;
use std::path::Path;
use std::path::PathBuf;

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

/// One entry of an `env_files` list — a path, or a
/// `{path, optional, prefix}` spec. ONE TYPE for the config DTO and
/// the instruction: the entry is carried AS WRITTEN, the way
/// [`crate::entity::WatchLayers`] carries its paths. The three shapes
/// co-exist in one list; the bare path form is required
/// (`optional` defaulting false, `prefix` defaulting empty):
///
/// ```yaml
/// env_files:
///   - ./one.env
///   - path: ./two.env
///     optional: true
///   - path: ./three.env
///     prefix: P_
/// ```
///
/// THE READER IS MANUAL: the spec form reads through a
/// `deny_unknown_fields` mirror — a typo'd key refuses the parse, the
/// key named; a table without `path` refuses `missing field`. The
/// spec's open door (unknown keys silently ignored) closes here.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
#[serde(untagged)]
pub enum EnvFile {
    /// The shortcut form — a bare path, required (`optional` defaults
    /// false, `prefix` empty).
    Path(PathBuf),
    /// The spec form — the path, its existence posture, and the
    /// rename at load.
    Spec {
        /// The env file's path — the same vocabulary the old
        /// `env_file` key spoke (relative, `$VAR` forms, `~`).
        path: PathBuf,
        /// `true` excuses a file that DOES NOT EXIST — the walk skips
        /// to the next entry and the attempt stands. Nothing else is
        /// excused: a file present but unreadable, or a malformed one,
        /// fails whatever this says.
        #[serde(default)]
        optional: bool,
        /// THE RENAME AT LOAD: every variable the file defines joins
        /// under `prefix` + its own name, and under no other — the
        /// raw name is never defined, so a later layer references
        /// `P_FOO` and a sibling line referencing `FOO` refuses, the
        /// variable named. Empty (the default) is today: the names
        /// pass through as written. The value is LITERAL — no `$VAR`
        /// expansion (a key's part; the `env` map's keys are literal
        /// too).
        #[serde(default)]
        prefix: String,
    },
}

impl EnvFile {
    /// The entry's path, either shape.
    pub fn path(&self) -> &Path {
        match self {
            EnvFile::Path(path) => path.as_path(),
            EnvFile::Spec { path, .. } => path.as_path(),
        }
    }

    /// Whether the entry excuses a MISSING file — `optional: true`;
    /// the bare path form is required, the default.
    pub fn optional(&self) -> bool {
        match self {
            EnvFile::Path(_) => false,
            EnvFile::Spec { optional, .. } => *optional,
        }
    }

    /// The entry's prefix — the rename at load; the bare path form
    /// carries none (empty).
    pub fn prefix(&self) -> &str {
        match self {
            EnvFile::Path(_) => "",
            EnvFile::Spec { prefix, .. } => prefix,
        }
    }
}

/// The spec form's raw YAML face: every key as written, the mirror
/// under `deny_unknown_fields` so a typo'd key refuses the parse (the
/// key named) and a table without `path` refuses `missing field`.
/// Translated through [`EnvFile`]'s manual [`Deserialize`] — the
/// [`HookScript`](crate::entity::HookScript) precedent.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EnvFileSpecRaw {
    path: PathBuf,
    #[serde(default)]
    optional: bool,
    #[serde(default)]
    prefix: String,
}

impl<'de> Deserialize<'de> for EnvFile {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct Visitor;

        impl<'de> serde::de::Visitor<'de> for Visitor {
            type Value = EnvFile;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("an env file entry (a path or a {path, optional, prefix} table)")
            }

            // The bare path form.
            fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<EnvFile, E> {
                Ok(EnvFile::Path(PathBuf::from(value)))
            }

            // The spec form — through the mirror, so the unknown-key
            // refusal is the mirror's own (`deny_unknown_fields`).
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                access: A,
            ) -> Result<EnvFile, A::Error> {
                let raw = EnvFileSpecRaw::deserialize(
                    serde::de::value::MapAccessDeserializer::new(access),
                )?;
                Ok(EnvFile::Spec {
                    path: raw.path,
                    optional: raw.optional,
                    prefix: raw.prefix,
                })
            }
        }

        deserializer.deserialize_any(Visitor)
    }
}

/// The `env_files` field's deserializer: a sequence is the list; a
/// BARE entry (the old field's whole vocabulary — a path; and,
/// symmetrically, a `{path, optional, prefix}` table) reads as ONE
/// item. The deprecated `env_file` alias rides the same attribute
/// line, so the old key folds into a one-item list before the field
/// is ever seen.
pub fn one_or_many<'de, D>(deserializer: D) -> Result<Vec<EnvFile>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    struct Visitor;

    impl<'de> serde::de::Visitor<'de> for Visitor {
        type Value = Vec<EnvFile>;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a list of env file entries (a path or a {path, optional, prefix} table)")
        }

        fn visit_seq<A: serde::de::SeqAccess<'de>>(
            self,
            mut access: A,
        ) -> Result<Vec<EnvFile>, A::Error> {
            let mut entries = Vec::new();
            while let Some(entry) = access.next_element::<EnvFile>()? {
                entries.push(entry);
            }
            Ok(entries)
        }

        fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<Vec<EnvFile>, E> {
            Ok(vec![EnvFile::Path(PathBuf::from(value))])
        }

        fn visit_map<A: serde::de::MapAccess<'de>>(
            self,
            access: A,
        ) -> Result<Vec<EnvFile>, A::Error> {
            let entry = EnvFile::deserialize(serde::de::value::MapAccessDeserializer::new(access))?;
            Ok(vec![entry])
        }
    }

    deserializer.deserialize_any(Visitor)
}

/// The four env layers with the file layers already parsed — exactly what
/// [`resolve_env`] merges. Built fresh at every spawn attempt; never cached.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ParsedEnvLayers {
    /// The process `env_files` list, parsed and merged in order
    /// (a later file's value stands over an earlier's for one key).
    pub process_file: BTreeMap<String, String>,
    /// Process `env` map — the values already EXPANDED (the spawn
    /// path's sequential pass resolved them before merging).
    pub process_env: BTreeMap<String, String>,
    /// The preset `env_files` list, parsed and merged in order.
    pub preset_file: BTreeMap<String, String>,
    /// Preset `env` map — the values already EXPANDED.
    pub preset_env: BTreeMap<String, String>,
}

/// The env-file grammar's failures — OUR error, not dotenvy's. The
/// parser never substitutes: a malformed line is named by its 1-based
/// number, an unreadable file by its OS words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EnvFileError {
    /// The file could not be read from disk. The KIND is the OS's own
    /// (`NotFound` is the one `optional` excuses — the missing-file
    /// posture; a permission error or a directory in the file's place
    /// speaks its own kind and never excuses). The message is boxed:
    /// the SIZE lesson (118's) — a bare `String` here pushed
    /// `ConfigError` over clippy's `result_large_err` threshold
    /// crate-wide.
    Io {
        kind: std::io::ErrorKind,
        message: Box<str>,
    },
    /// A line the grammar cannot speak, named by its 1-based number.
    Malformed { line: usize, text: String },
}

impl std::fmt::Display for EnvFileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io { message, .. } => write!(f, "could not be read: {message}"),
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
    let text = std::fs::read_to_string(path).map_err(|err| EnvFileError::Io {
        kind: err.kind(),
        message: err.to_string().into(),
    })?;
    parse_env_file(&text)
}

/// Merge the env layers per-key, lowest → highest precedence:
///
/// 1. the daemon's inherited environment (base layer)
/// 2. process `env_files`
/// 3. process `env` map
/// 4. preset `env_files`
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

    // ---- the env_files entry (119) ----

    #[test]
    fn an_entry_reads_as_a_path_or_a_spec() {
        // THE SHORTCUT FORM: a bare path.
        let entry: EnvFile = yaml_serde::from_str("./one.env").expect("the path form parses");
        assert_eq!(entry.path(), Path::new("./one.env"));
        assert!(!entry.optional(), "the bare path form is required");
        assert_eq!(entry.prefix(), "", "the bare path carries no prefix");

        // THE SPEC FORM: the `{path, optional, prefix}` table.
        let entry: EnvFile = yaml_serde::from_str("{path: ./two.env, optional: true}")
            .expect("the spec form parses");
        assert_eq!(entry.path(), Path::new("./two.env"));
        assert!(entry.optional(), "the spec carries the flag");
        assert_eq!(entry.prefix(), "", "`prefix` defaults empty");

        // An entry that is NEITHER — a number, a bool — speaks the
        // reader's own words (the manual reader's expecting; the old
        // untagged enum's generic words are gone with the derive).
        let err = yaml_serde::from_str::<EnvFile>("7").expect_err("a number is no entry");
        assert!(
            err.to_string().contains(
                "expected an env file entry (a path or a {path, optional, prefix} table)"
            ),
            "the reader's own words: {err}"
        );
    }

    #[test]
    fn optional_defaults_false() {
        // The spec form without the flag: required, like the bare path.
        let entry: EnvFile =
            yaml_serde::from_str("{path: ./three.env}").expect("the spec parses bare");
        assert_eq!(entry.path(), Path::new("./three.env"));
        assert!(!entry.optional(), "`optional` defaults false");
    }

    #[test]
    fn a_prefix_rides_the_spec_form_and_defaults_empty() {
        // THE PREFIX WRITTEN: the key reads, LITERAL — no `$VAR`
        // expansion at the key's seat.
        let entry: EnvFile =
            yaml_serde::from_str("{path: ./p.env, prefix: 'P_$N'}").expect("the prefix parses");
        assert_eq!(
            entry.prefix(),
            "P_$N",
            "the prefix is literal — a key's part, never expanded"
        );
        // THE BARE TABLE without the key: empty — today.
        let entry: EnvFile =
            yaml_serde::from_str("{path: ./p.env, optional: true}").expect("parses");
        assert_eq!(entry.prefix(), "", "the key absent is empty");
    }

    #[test]
    fn a_typoed_key_refuses_the_parse_naming_the_key() {
        // THE SPEC'S OPEN DOOR CLOSES: an unknown key refuses — the
        // mirror's own `deny_unknown_fields` words, the key named
        // (`optional`'s typos refused with it).
        let err = yaml_serde::from_str::<EnvFile>("{path: ./p.env, prefx: P_}")
            .expect_err("a typo'd key refuses");
        let words = err.to_string();
        assert!(words.contains("unknown field"), "the refusal: {words}");
        assert!(words.contains("prefx"), "the key named: {words}");

        // A table without `path` refuses `missing field`.
        let err = yaml_serde::from_str::<EnvFile>("{optional: true}").expect_err("no path refuses");
        let words = err.to_string();
        assert!(words.contains("missing field"), "the refusal: {words}");
        assert!(words.contains("path"), "the field named: {words}");
    }

    #[test]
    fn one_or_many_reads_a_bare_entry_or_a_list() {
        // A BARE PATH under the field reads as one item — through a
        // Process parse, the field's own deserializer.
        let text = "name: api\ncmd: /bin/true\ncwd: .\nenv_files: ./one.env\n";
        let process: super::super::Process =
            yaml_serde::from_str(text).expect("the bare path reads as one item");
        assert_eq!(process.env_files.len(), 1);
        assert_eq!(process.env_files[0].path(), Path::new("./one.env"));

        // A BARE TABLE reads as one item too — symmetric with the
        // alias (the same visitor), the prefix riding.
        let text = "name: api\ncmd: /bin/true\ncwd: .\nenv_files: {path: ./two.env, optional: true, prefix: P_}\n";
        let process: super::super::Process =
            yaml_serde::from_str(text).expect("the bare table reads as one item");
        assert_eq!(process.env_files.len(), 1);
        assert!(process.env_files[0].optional());
        assert_eq!(process.env_files[0].prefix(), "P_");

        // A SEQUENCE is the list — both shapes co-exist in one list.
        let text = "\
name: api
cmd: /bin/true
cwd: .
env_files:
  - ./one.env
  - path: ./two.env
    optional: true
  - {path: ./three.env, prefix: S_}
";
        let process: super::super::Process = yaml_serde::from_str(text).expect("the list parses");
        assert_eq!(process.env_files.len(), 3);
        assert_eq!(process.env_files[0].path(), Path::new("./one.env"));
        assert!(process.env_files[1].optional());
        assert!(!process.env_files[2].optional());
        assert_eq!(process.env_files[2].prefix(), "S_");
    }

    #[test]
    fn the_alias_folds_into_a_one_item_list() {
        // `env_file: x.env` through a Process parse reads EXACTLY as
        // `env_files: [x.env]` — one REQUIRED entry.
        let text = "\
name: api
cmd: /bin/true
cwd: .
env_file: ./x.env
";
        let process: super::super::Process = yaml_serde::from_str(text).expect("the alias parses");
        assert_eq!(process.env_files.len(), 1, "one item");
        assert_eq!(process.env_files[0].path(), Path::new("./x.env"));
        assert!(
            !process.env_files[0].optional(),
            "the alias is one REQUIRED entry"
        );
    }

    #[test]
    fn the_alias_beside_the_list_refuses_the_parse() {
        // Both keys on one struct refuse — the alias shares its
        // field's slot in the derived reader, so the co-existence is
        // serde's own duplicate-field error, named by the file's
        // parse.
        let text = "\
name: api
cmd: /bin/true
cwd: .
env_file: ./old.env
env_files: [./new.env]
";
        let err = yaml_serde::from_str::<super::super::Process>(text)
            .expect_err("the co-existence refuses");
        assert!(
            err.to_string().contains("duplicate field"),
            "serde's own refusal: {err}"
        );
        assert!(
            err.to_string().contains("env_files"),
            "the field named: {err}"
        );
    }

    #[test]
    fn a_missing_file_and_an_unreadable_one_speak_different_kinds() {
        let dir = std::env::temp_dir().join(format!("necro119-kinds-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create the temp dir");

        // A MISSING file: `NotFound` — the one kind `optional` excuses.
        let err = read_env_file(&dir.join("ghosts.env")).expect_err("missing file");
        match &err {
            EnvFileError::Io { kind, .. } => {
                assert_eq!(*kind, std::io::ErrorKind::NotFound, "{err:?}");
            }
            other => panic!("a missing file speaks Io: {other:?}"),
        }

        // A DIRECTORY in the file's place: present, but unreadable —
        // its OWN kind, never excused. The Display keeps its word for
        // word.
        let err = read_env_file(&dir).expect_err("a directory is unreadable");
        match &err {
            EnvFileError::Io { kind, .. } => {
                assert_eq!(*kind, std::io::ErrorKind::IsADirectory, "{err:?}");
            }
            other => panic!("a directory speaks Io: {other:?}"),
        }
        assert!(
            err.to_string().starts_with("could not be read:"),
            "the Display word for word: {err}"
        );

        std::fs::remove_dir_all(&dir).expect("clean the temp dir");
    }
}
