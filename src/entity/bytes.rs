//! The byte-count vocabulary — one home for every config byte budget's
//! words (the duration vocabulary's sibling, `duration.rs`). INPUT
//! accepts both forms: the bare number is BYTES (`2097152` ≡ `"2MiB"`)
//! and the humanized string — `^[0-9]+(B|KiB|MiB|GiB)$`, the IEC
//! spellings necroproc already prints, exact case, no spaces, no
//! fractions (`"4.5MiB"`, `"4 MiB"`, `"4MB"`, `"4mib"`, a unit-less
//! STRING, overflow all refuse; ZERO is legal — what zero MEANS is the
//! field's business). EMISSION is always the humanized string —
//! [`humanize`] prefers the largest exact unit (`2097152`→`"2MiB"`,
//! `1572864`→`"1536KiB"`, `1023`→`"1023B"`), so the emitted form parses
//! back to the same count: round-trip exact, one grammar in the config,
//! on the wire, and in the docs. The deserialized type is THE type —
//! `u64` — no newtype on the config's surface; [`RawBytes`] and the
//! `deserialize_opt` shim are the input plumbing only.
//!
//! TWO HUMANIZERS, TWO LAWS: the telemetry's (`humanize_bytes`,
//! `src/cli/status.rs`) keeps its one decimal and its space and does
//! not parse back — a reading, not a grammar. Neither folds into the
//! other.
//!
//! THE ENV IS ALL STRINGS: envy hands a custom visitor the raw text,
//! so an env-layered byte budget is read through [`parse_env`] —
//! digits alone are bytes there (a shell writes no quotes around a
//! number), anything else is [`parse`].

use serde::Deserialize;
use serde::de;
use serde::de::Deserializer;
use serde::de::Visitor;
use serde::ser::Serializer;

use schemars::Schema;
use schemars::SchemaGenerator;

/// The string grammar, spoken verbatim by the schema leaf: digits
/// then one of the four units, exact case. A unit-less STRING is not
/// the grammar — `capacity: "5"` refuses; the bare form is the number,
/// not prose.
const GRAMMAR: &str = "^[0-9]+(B|KiB|MiB|GiB)$";

/// The units, as the arithmetic speaks them: a kibibyte, a mebibyte, a
/// gibibyte — 1,024 of the unit beneath.
pub const KIB: u64 = 1024;
pub const MIB: u64 = 1024 * KIB;
pub const GIB: u64 = 1024 * MIB;

/// The refusal every bad spelling shares — the message names the
/// grammar, as the duration's does.
fn refuse(text: &str) -> String {
    format!(
        "'{text}' is not a byte count — the grammar is a number with one of the units B, KiB, MiB, GiB (exact case, no spaces)"
    )
}

/// Parse the humanized form: strict `[0-9]+(B|KiB|MiB|GiB)`. A bare
/// number-string (`"5"`) is NOT the grammar — the bare form is the
/// JSON/YAML number (and, in the env, [`parse_env`]'s).
pub fn parse(text: &str) -> Result<u64, String> {
    let (digits, unit) = match text.find(|c: char| !c.is_ascii_digit()) {
        // The first non-digit starts the unit — the rest must be
        // exactly one of the known spellings.
        Some(i) => text.split_at(i),
        // Digits to the end — the unit is missing entirely.
        None => {
            return Err(refuse(text));
        }
    };
    // No digits before the unit (`MiB`, ` 5MiB`) is no number at all.
    if digits.is_empty() {
        return Err(refuse(text));
    }
    let value: u64 = digits
        .parse()
        .map_err(|_| format!("'{text}' overflows the u64 the byte counts count in"))?;
    let unit_bytes = match unit {
        "B" => 1,
        "KiB" => KIB,
        "MiB" => MIB,
        "GiB" => GIB,
        _ => return Err(refuse(text)),
    };
    value
        .checked_mul(unit_bytes)
        .ok_or_else(|| format!("'{text}' overflows the u64 the byte counts count in"))
}

/// The env's read: every env value is a string, and a shell writes no
/// unit around a number — digits alone are BYTES here (`2048`,
/// `007`), anything else goes through [`parse`] (`2MiB`, `512KiB`).
/// A value that refuses names the grammar exactly as the config's
/// does.
pub fn parse_env(text: &str) -> Result<u64, String> {
    if !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit()) {
        return text
            .parse()
            .map_err(|_| format!("'{text}' overflows the u64 the byte counts count in"));
    }
    parse(text)
}

/// The humanized emission: the largest exact unit preferred
/// (GiB → MiB → KiB → B), so `2097152`→`"2MiB"`, `1572864`→`"1536KiB"`,
/// `1023`→`"1023B"` — always exactly [`parse`]'s input, one grammar in
/// both directions. Zero speaks its smallest-honest form: `"0B"`.
pub fn humanize(bytes: u64) -> String {
    for (unit, unit_bytes) in [("GiB", GIB), ("MiB", MIB), ("KiB", KIB)] {
        if bytes != 0 && bytes.is_multiple_of(unit_bytes) {
            return format!("{}{unit}", bytes / unit_bytes);
        }
    }
    format!("{bytes}B")
}

/// The raw byte-count form a deserializer hands us — the bare number
/// (bytes) or the humanized string — resolved to a count. The input
/// shim ONLY: config fields hold the plain `u64` this yields.
#[derive(Debug, PartialEq, Eq)]
pub struct RawBytes(pub u64);

impl<'de> Deserialize<'de> for RawBytes {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(FormVisitor).map(RawBytes)
    }
}

/// The form visitor: bare number = bytes, string = [`parse`].
/// Anything else (a map, a float, a negative) refuses.
struct FormVisitor;

impl Visitor<'_> for FormVisitor {
    type Value = u64;

    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("a byte count — bare bytes (`2097152`) or humanized (`\"2MiB\"`, `\"512KiB\"`)")
    }

    fn visit_u64<E: de::Error>(self, bytes: u64) -> Result<Self::Value, E> {
        Ok(bytes)
    }

    fn visit_i64<E: de::Error>(self, value: i64) -> Result<Self::Value, E> {
        u64::try_from(value).map_err(|_| de::Error::custom("byte counts are unsigned"))
    }

    fn visit_str<E: de::Error>(self, text: &str) -> Result<Self::Value, E> {
        parse(text).map_err(de::Error::custom)
    }
}

/// The `Option<u64>` field shim: null → `None`; otherwise the raw
/// form. Pairs with [`serialize_opt`] on the Serialize side and
/// `schema_opt` on the schema side.
pub fn deserialize_opt<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<u64>, D::Error> {
    struct OptVisitor;

    impl<'de> Visitor<'de> for OptVisitor {
        type Value = Option<u64>;

        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("a byte count or null — bare bytes (`2097152`) or humanized (`\"2MiB\"`)")
        }

        fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_some<D: Deserializer<'de>>(
            self,
            deserializer: D,
        ) -> Result<Self::Value, D::Error> {
            deserializer.deserialize_any(FormVisitor).map(Some)
        }
    }

    deserializer.deserialize_option(OptVisitor)
}

/// Emit the humanized string — `"2MiB"`, `"512KiB"`, `"0B"`. The wire
/// speaks ONE form; the bare number stays a legal INPUT form only.
pub fn serialize<S: Serializer>(bytes: &u64, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(&humanize(*bytes))
}

/// The `Option<u64>` emission: `None` → null, `Some` → the humanized
/// string.
pub fn serialize_opt<S: Serializer>(bytes: &Option<u64>, serializer: S) -> Result<S::Ok, S::Error> {
    match bytes {
        Some(bytes) => serialize(bytes, serializer),
        None => serializer.serialize_none(),
    }
}

/// The byte-count leaf's schema shape — the grammar as a pattern
/// beside the bare-bytes integer:
/// `anyOf [integer (≥ 0), string (pattern)]`.
pub fn schema(_gen: &mut SchemaGenerator) -> Schema {
    serde_json::from_value(serde_json::json!({
        "anyOf": [
            {"type": "integer", "minimum": 0},
            {"type": "string", "pattern": GRAMMAR}
        ]
    }))
    .expect("the byte-count leaf is a literal schema")
}

/// The optional leaf — `null` joins the union:
/// `anyOf [null, integer (≥ 0), string (pattern)]`.
pub fn schema_opt(_gen: &mut SchemaGenerator) -> Schema {
    serde_json::from_value(serde_json::json!({
        "anyOf": [
            {"type": "null"},
            {"type": "integer", "minimum": 0},
            {"type": "string", "pattern": GRAMMAR}
        ]
    }))
    .expect("the byte-count leaf is a literal schema")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_unit_parses_to_the_same_count() {
        assert_eq!(parse("512B"), Ok(512));
        assert_eq!(parse("7KiB"), Ok(7 * 1024));
        assert_eq!(parse("2MiB"), Ok(2 * 1024 * 1024));
        assert_eq!(parse("1GiB"), Ok(1024 * 1024 * 1024));
        // Zero is legal — what it MEANS is the field's business.
        assert_eq!(parse("0B"), Ok(0));
        assert_eq!(parse("0MiB"), Ok(0));
        // Leading zeros are digits: the grammar's letter.
        assert_eq!(parse("007B"), Ok(7));
    }

    #[test]
    fn the_junk_forms_refuse() {
        for junk in [
            "4.5MiB", "4 MiB", "4MB", "4mib", "4Mib", "4KIB", "5", "", "MiB", "-5MiB", "+5MiB",
            "5MiB ", " 5MiB", "5 GiB", "5GiB!",
        ] {
            assert!(parse(junk).is_err(), "'{junk}' must refuse");
        }
        // The refusal names the grammar.
        let message = parse("4.5MiB").expect_err("a fraction refuses");
        assert!(message.contains("B, KiB, MiB, GiB"), "{message}");
        assert!(message.contains("'4.5MiB'"), "{message}");
    }

    #[test]
    fn the_overflow_refuses() {
        // The digit count alone overflows u64…
        assert!(parse("99999999999999999999B").is_err());
        assert!(parse("18446744073709551616B").is_err());
        // …and so does the unit's multiplier (u64::MAX kibibytes cannot
        // be bytes).
        assert!(parse("18446744073709551615KiB").is_err());
    }

    #[test]
    fn the_emission_prefers_the_largest_exact_unit() {
        assert_eq!(humanize(2 * MIB), "2MiB");
        assert_eq!(humanize(3 * GIB), "3GiB");
        assert_eq!(humanize(MIB), "1MiB");
        assert_eq!(humanize(1024), "1KiB");
        assert_eq!(humanize(1023), "1023B");
        // Exact kibibytes when the mebibytes aren't.
        assert_eq!(humanize(1_572_864), "1536KiB");
        // Inexact units stay in plain bytes.
        assert_eq!(humanize(1_572_865), "1572865B");
        assert_eq!(humanize(0), "0B");
    }

    #[test]
    fn the_emission_round_trips_through_the_parse() {
        for bytes in [
            0u64,
            1,
            511,
            512,
            1023,
            1024,
            1536,
            KIB,
            MIB,
            2 * MIB,
            MIB - 1,
            GIB,
            3 * GIB,
        ] {
            let spoken = humanize(bytes);
            assert_eq!(parse(&spoken), Ok(bytes), "'{spoken}' must round-trip");
            assert_eq!(
                parse_env(&spoken),
                Ok(bytes),
                "'{spoken}' must round-trip through the env's read too"
            );
        }
    }

    #[test]
    fn the_env_read_takes_digits_as_bytes() {
        assert_eq!(parse_env("2097152"), Ok(2 * MIB));
        assert_eq!(parse_env("007"), Ok(7));
        assert_eq!(parse_env("0"), Ok(0));
        assert_eq!(parse_env("2048KiB"), Ok(2 * MIB), "the grammar rides too");
        assert!(
            parse_env("18446744073709551616").is_err(),
            "the bare number overflows too"
        );
        for junk in ["", "4.5MiB", "4 MiB", "4MB", "abc", "-5"] {
            assert!(parse_env(junk).is_err(), "'{junk}' must refuse");
        }
    }

    #[test]
    fn the_raw_form_shim_speaks_both_input_forms() {
        assert_eq!(
            serde_json::from_str::<RawBytes>("2097152").expect("bare"),
            RawBytes(2 * MIB),
            "the bare number is bytes"
        );
        assert_eq!(
            serde_json::from_str::<RawBytes>(r#""512KiB""#).expect("humanized"),
            RawBytes(512 * 1024)
        );
        assert!(serde_json::from_str::<RawBytes>("-1").is_err(), "unsigned");
        assert!(
            serde_json::from_str::<RawBytes>("4.5").is_err(),
            "a float is not a byte count"
        );
        assert!(
            serde_json::from_str::<RawBytes>(r#""2097152""#).is_err(),
            "the unit-less string is not the grammar — the bare form is the number"
        );
        assert!(
            serde_json::from_str::<RawBytes>(r#"{"bytes": 3}"#).is_err(),
            "a map is not a byte count"
        );
    }

    #[test]
    fn the_opt_shim_joins_null_to_the_union() {
        // Through the shim fn itself — Option<u64> as a TYPE would ride
        // u64's default serde impl; the shim is the config field's
        // deserialize_with.
        let opt = |text: &str| {
            let mut de = serde_json::Deserializer::from_str(text);
            deserialize_opt(&mut de)
        };
        assert_eq!(opt("null").expect("null"), None);
        assert_eq!(opt("2097152").expect("bare"), Some(2 * MIB));
        assert_eq!(opt(r#""2MiB""#).expect("humanized"), Some(2 * MIB));
    }

    #[test]
    fn the_emission_is_always_the_humanized_string() {
        // A field carrying the shim speaks the string form (a bare u64's
        // default serde impl would emit the number — the whole point of
        // the shims).
        #[derive(serde::Serialize)]
        struct Shimmed(#[serde(serialize_with = "serialize")] u64);
        assert_eq!(
            serde_json::to_value(Shimmed(2 * MIB)).expect("serialize"),
            serde_json::json!("2MiB")
        );
        #[derive(serde::Serialize)]
        struct OptShimmed(#[serde(serialize_with = "serialize_opt")] Option<u64>);
        assert_eq!(
            serde_json::to_value(OptShimmed(Some(512 * 1024))).expect("serialize"),
            serde_json::json!("512KiB")
        );
        assert_eq!(
            serde_json::to_value(OptShimmed(None)).expect("serialize"),
            serde_json::json!(null)
        );
    }

    #[test]
    fn the_schema_leaves_speak_both_forms() {
        let leaf = serde_json::to_value(schema(&mut SchemaGenerator::default()))
            .expect("the schema serializes");
        assert_eq!(
            leaf["anyOf"][0],
            serde_json::json!({"type": "integer", "minimum": 0}),
            "{leaf}"
        );
        assert_eq!(
            leaf["anyOf"][1]["pattern"],
            serde_json::json!("^[0-9]+(B|KiB|MiB|GiB)$"),
            "{leaf}"
        );
        let optional = serde_json::to_value(schema_opt(&mut SchemaGenerator::default()))
            .expect("the schema serializes");
        assert_eq!(optional["anyOf"][0], serde_json::json!({"type": "null"}));
    }
}
