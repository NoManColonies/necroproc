//! Process env resolution: the `env` map (declaration-order pairs —
//! the sequential expansion's surface), env_file parsing, the
//! `env_files` entry (a path or a `{path, optional, prefix}` spec),
//! the `env_whitelist` delivery gate (the patterns compiled as the
//! config reads), and the pure layer merge. The env_files themselves
//! are re-read fresh at EVERY spawn attempt (the spawn path reads
//! them, then calls [`resolve_env`]); this module keeps the parsing
//! and merging split as pure functions — unit-testable without disk
//! or process env.

use std::collections::BTreeMap;
use std::path::Path;
use std::path::PathBuf;

use regex::Regex;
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

/// The `env_whitelist` list — THE DELIVERY GATE (134): a name reaches
/// the child's env only if the WHOLE of it matches one of the
/// patterns. Carried on the process, the preset and every hook
/// entry (a hook's list is its own — the process's never reaches
/// it); a process/preset edit restarts the running attempt in
/// place, a hook's syncs only. THE TWO FACTS STAY APART: absent
/// (`None` at the field — a bare `env_whitelist:` is YAML's null) is
/// NO GATE — every name delivers, the map byte-for-byte yesterday's;
/// `[]` is a gate admitting NOTHING. THE COMPILE RIDES THE DTO:
/// each pattern compiles AS the config reads — wrapped `^(?:…)$` so
/// the match is the whole name (a written `^`/`$` is harmless) — and
/// the compiled set rides this struct's clones onto the instruction
/// and the birth snapshot; NOTHING COMPILES AT A DELIVERY. The
/// apply's fresh parse compiles again — the compiled set lives and
/// dies with the DTO it rides. Equality speaks the WRITTEN patterns
/// (the diff's truth: two compiles of one pattern are one list); the
/// wire speaks them too. A LIST ONLY — a bare pattern (a string, not
/// a list) refuses the parse; so does a pattern the regex crate
/// refuses, the pattern and the crate's words after it.
#[derive(Clone, Debug)]
pub struct EnvFilters {
    /// The patterns AS WRITTEN — what equality reads and the wire
    /// speaks.
    patterns: Vec<String>,
    /// The compiled set, in declaration order. `admits` is any
    /// pattern's match; an EMPTY set admits nothing.
    compiled: Vec<Regex>,
}

impl EnvFilters {
    /// Compile the written patterns — the field's own read, at the
    /// parse. The whole-name wrap happens here: the config author
    /// writes the family (`APP_.*`), the gate matches the name whole.
    fn compile(patterns: Vec<String>) -> Result<Self, String> {
        let mut compiled = Vec::with_capacity(patterns.len());
        for pattern in &patterns {
            let built = Regex::new(&format!("^(?:{pattern})$"))
                .map_err(|err| format!("invalid `env_whitelist` pattern `{pattern}`: {err}"))?;
            compiled.push(built);
        }
        Ok(EnvFilters { patterns, compiled })
    }

    /// THE GATE'S ONE QUESTION: does the whole name match any
    /// pattern? An empty list admits nothing.
    pub fn admits(&self, name: &str) -> bool {
        self.compiled.iter().any(|re| re.is_match(name))
    }
}

impl PartialEq for EnvFilters {
    /// The WRITTEN patterns are the truth — the apply's compare reads
    /// them (the compiled set is their consequence, never compared).
    fn eq(&self, other: &Self) -> bool {
        self.patterns == other.patterns
    }
}

impl Eq for EnvFilters {}

impl<'de> Deserialize<'de> for EnvFilters {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct Visitor;

        impl<'de> serde::de::Visitor<'de> for Visitor {
            type Value = EnvFilters;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a list of `env_whitelist` patterns")
            }

            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                self,
                mut access: A,
            ) -> Result<EnvFilters, A::Error> {
                let mut patterns = Vec::new();
                while let Some(pattern) = access.next_element::<String>()? {
                    patterns.push(pattern);
                }
                EnvFilters::compile(patterns).map_err(serde::de::Error::custom)
            }
        }

        deserializer.deserialize_seq(Visitor)
    }
}

impl Serialize for EnvFilters {
    /// The wire speaks the patterns AS WRITTEN — the compiled set is
    /// a parse-time fact, never serialized.
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(&self.patterns)
    }
}

/// The `env_whitelist` field's schema leaf — a list of strings (the
/// compiled set is a parse-time fact, invisible to the config
/// format). `schema_with` fields keep their doc-comment descriptions.
pub fn schema_env_whitelist(_gen: &mut SchemaGenerator) -> Schema {
    serde_json::from_value(serde_json::json!({
        "type": "array",
        "items": {"type": "string"},
        "default": [],
    }))
    .expect("the env filters leaf is a literal schema")
}

/// THE CUT (135) — one name's rename at delivery: the LONGEST listed
/// prefix the name BEGINS with comes off, once (ruled: several listed
/// prefixes matching one name — the longest; the list's order never
/// matters and no entry is shadowed). The remainder is NEVER
/// re-tested — a remainder that still begins with a listed prefix
/// stands cut once. A cut leaving NOTHING (the name is the prefix)
/// leaves the name standing (ruled); an empty entry matches every
/// name and removes nothing — a no-op by construction. A LITERAL
/// cut: the std's own `str` work, no regex, nothing compiles.
pub fn cut_env_prefix<'a>(name: &'a str, prefixes: &[&str]) -> &'a str {
    let mut best = 0usize;
    for prefix in prefixes {
        if prefix.len() > best && name.starts_with(prefix) {
            best = prefix.len();
        }
    }
    if best == 0 || best >= name.len() {
        name
    } else {
        &name[best..]
    }
}

/// THE CUT AT DELIVERY (135): the map rebuilt — a name the STANDING
/// set holds (the bequeathed AND the `env` maps' own names at the
/// raise's seat — the cut sits between the files and the map, the
/// gate's own seat, ruled; the deltas so far AND a hook's own map's
/// names at a hook's) is delivered as is, the bequest and the map
/// never cut; every other name takes [`cut_env_prefix`] against the
/// process and preset lists as ONE set (a prefix either names is
/// cut; an empty set at both is NO CUT — the map byte-for-byte).
/// THE REBUILD IS TWO PASSES: the uncut pairs land first, the cut
/// pairs over them — THE CUT WINS a born name of its remainder,
/// silently (ruled), whatever the key order; within the cut pass
/// the pairs land in key order, so of two cut names landing on one
/// remainder the LATER wins. And A CUT NEVER LANDS ON A STANDING
/// NAME: a pair whose remainder is bequeathed or declared is
/// DROPPED — the map's (and the bequest's) own value stands, the
/// cut not affecting them (ruled). A DELIVERY fact, never an
/// expansion one — the plan, every field's expansion and the
/// watcher read the whole env under the ORIGINAL names.
pub fn strip_delivered_env(
    env: &mut BTreeMap<String, String>,
    standing: &[String],
    process: &[String],
    preset: &[String],
) {
    if process.is_empty() && preset.is_empty() {
        return;
    }
    let prefixes: Vec<&str> = process
        .iter()
        .chain(preset.iter())
        .map(String::as_str)
        .collect();
    let taken = std::mem::take(env);
    // THE REBUILD: the uncut pairs land first, the cut pairs over
    // them — THE CUT WINS a born name of its remainder, whatever the
    // key order; within the cut pass the pairs land in key order, so
    // of two cut names landing on one remainder the LATER wins.
    let mut cut_pairs = Vec::new();
    for (name, value) in taken {
        if standing.contains(&name) {
            env.insert(name, value);
            continue;
        }
        let cut = cut_env_prefix(&name, &prefixes);
        if cut.len() == name.len() {
            env.insert(name, value);
        } else {
            cut_pairs.push((cut.to_string(), value));
        }
    }
    for (name, value) in cut_pairs {
        // A CUT NEVER LANDS ON A STANDING NAME (ruled: the cut does
        // not affect the same-level env map, the bequest or the
        // secrets) — its remainder is theirs, the pair dropped.
        if standing.contains(&name) {
            continue;
        }
        env.insert(name, value);
    }
}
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
mod tests;
