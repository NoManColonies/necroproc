//! The duration vocabulary — one home for every config duration's
//! words. INPUT accepts both forms: the bare number is SECONDS
//! (`3` ≡ `"3s"` — exactly the `stop_timeout` convention the config
//! has always spoken, so nothing existing breaks) and the humanized
//! string — `[0-9]+(ms|s|m|h)`, lowercase, no spaces, no fractions
//! (`"1.5s"`, `"10S"`, `"5sec"`, `"10 s"` refuse; overflow refuses;
//! ZERO is legal — what zero MEANS is the field's business).
//! EMISSION is always the humanized string — [`humanize`] prefers
//! the largest exact unit (`3600s`→`"1h"`, `90s`→`"90s"`,
//! `2000ms`→`"2s"`, `250ms`→`"250ms"`), so the emitted form parses
//! back to the same [`Duration`]: round-trip exact, one grammar on
//! the wire, in the schema, and in the docs. The deserialized type
//! is THE type — `std::time::Duration` — no newtype on the config's
//! surface; [`RawDuration`] and the `deserialize_opt` shim are the
//! input plumbing only.

use std::time::Duration;

use serde::Deserialize;
use serde::de;
use serde::de::Deserializer;
use serde::de::Visitor;
use serde::ser::Serializer;

use schemars::Schema;
use schemars::SchemaGenerator;

/// The string grammar, spoken verbatim by the schema leaf: digits
/// then one lowercase unit. A unit-less STRING is not the grammar —
/// `timeout: "5"` refuses; the bare form is the number, not prose.
const GRAMMAR: &str = "^[0-9]+(ms|s|m|h)$";

/// Parse the humanized form: strict `[0-9]+(ms|s|m|h)`. A bare
/// number-string (`"5"`) is NOT the grammar — the bare form is the
/// JSON/YAML number.
pub fn parse(text: &str) -> Result<Duration, String> {
    let (digits, unit) = match text.find(|c: char| !c.is_ascii_digit()) {
        // The first non-digit starts the unit — the rest must be
        // exactly one of the known spellings.
        Some(i) => text.split_at(i),
        // Digits to the end — the unit is missing entirely.
        None => {
            return Err(format!(
                "'{text}' is not a duration — the grammar is a number with one of the units ms, s, m, h (lowercase, no spaces)"
            ));
        }
    };
    let value: u64 = digits
        .parse()
        .map_err(|_| format!("'{text}' overflows the u64 the durations count in"))?;
    let window = match unit {
        "ms" => Duration::from_millis(value),
        "s" => Duration::from_secs(value),
        "m" => Duration::from_secs(
            value
                .checked_mul(60)
                .ok_or_else(|| format!("'{text}' overflows the u64 the durations count in"))?,
        ),
        "h" => Duration::from_secs(
            value
                .checked_mul(3600)
                .ok_or_else(|| format!("'{text}' overflows the u64 the durations count in"))?,
        ),
        _ => {
            return Err(format!(
                "'{text}' is not a duration — the grammar is a number with one of the units ms, s, m, h (lowercase, no spaces)"
            ));
        }
    };
    Ok(window)
}

/// The humanized emission: the largest exact unit preferred
/// (h → m → s → ms), so `3600s`→`"1h"`, `90s`→`"90s"`,
/// `2000ms`→`"2s"`, `250ms`→`"250ms"` — always exactly [`parse`]'s
/// input, one grammar in both directions. The vocabulary's smallest
/// unit is the millisecond; sub-millisecond nanos are beneath it.
pub fn humanize(window: Duration) -> String {
    let total_ms = window.as_millis();
    // Zero speaks its smallest-honest form: "0s".
    if total_ms == 0 {
        return "0s".to_string();
    }
    if total_ms.is_multiple_of(1000) {
        let total_s = total_ms / 1000;
        if total_s.is_multiple_of(3600) {
            return format!("{}h", total_s / 3600);
        }
        if total_s.is_multiple_of(60) {
            return format!("{}m", total_s / 60);
        }
        return format!("{total_s}s");
    }
    format!("{total_ms}ms")
}

/// The raw duration form a deserializer hands us — the bare number
/// (seconds) or the humanized string — resolved to a [`Duration`].
/// The input shim ONLY: config fields and the check visitor hold
/// the plain [`Duration`] this yields (`.0`).
#[derive(Debug, PartialEq, Eq)]
pub struct RawDuration(pub Duration);

impl<'de> Deserialize<'de> for RawDuration {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(FormVisitor).map(RawDuration)
    }
}

/// The form visitor: bare number = seconds, string = [`parse`].
/// Anything else (a map, a float, a negative) refuses.
struct FormVisitor;

impl Visitor<'_> for FormVisitor {
    type Value = Duration;

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a duration — bare seconds (`10`) or humanized (`\"10s\"`, `\"250ms\"`)")
    }

    fn visit_u64<E: de::Error>(self, secs: u64) -> Result<Self::Value, E> {
        Ok(Duration::from_secs(secs))
    }

    fn visit_i64<E: de::Error>(self, value: i64) -> Result<Self::Value, E> {
        u64::try_from(value)
            .map(Duration::from_secs)
            .map_err(|_| de::Error::custom("durations are unsigned"))
    }

    fn visit_str<E: de::Error>(self, text: &str) -> Result<Self::Value, E> {
        parse(text).map_err(de::Error::custom)
    }
}

/// The `Option<Duration>` field shim: null → `None`; otherwise the
/// raw form. Pairs with [`serialize_opt`] on the Serialize side and
/// `schema_opt` on the schema side.
pub fn deserialize_opt<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Duration>, D::Error> {
    struct OptVisitor;

    impl<'de> Visitor<'de> for OptVisitor {
        type Value = Option<Duration>;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a duration or null — bare seconds (`10`) or humanized (`\"10s\"`)")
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

/// Emit the humanized string — `"5s"`, `"250ms"`, `"2m"`. The wire
/// speaks ONE form; the bare number stays a legal INPUT form only.
pub fn serialize<S: Serializer>(window: &Duration, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(&humanize(*window))
}

/// The `Option<Duration>` emission: `None` → null, `Some` → the
/// humanized string.
pub fn serialize_opt<S: Serializer>(
    window: &Option<Duration>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    match window {
        Some(window) => serialize(window, serializer),
        None => serializer.serialize_none(),
    }
}

/// The duration leaf's schema shape — the grammar as a pattern beside
/// the bare-seconds integer:
/// `anyOf [integer (≥ 0), string (pattern)]`.
///
/// This is ALSO the survival variant's schema arm: schemars applies
/// the externally-tagged method-key wrap (`{"timeout": <payload>}`)
/// ITSELF around whatever a `schema_with` fn returns, so the arm
/// speaks the PAYLOAD — the bare leaf — and the schema shape
/// `timeout: "3s"` (the author's spelling) is exactly what the LSP
/// validates against. (The first cut returned the wrapped object and
/// double-wrapped it — the schema demanded
/// `timeout: {timeout: "3s"}`, the shape the parser correctly
/// refuses.)
pub fn schema(_gen: &mut SchemaGenerator) -> Schema {
    serde_json::from_value(serde_json::json!({
        "anyOf": [
            {"type": "integer", "minimum": 0},
            {"type": "string", "pattern": GRAMMAR}
        ]
    }))
    .expect("the duration leaf is a literal schema")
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
    .expect("the duration leaf is a literal schema")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_unit_parses_to_the_same_duration() {
        assert_eq!(parse("250ms"), Ok(Duration::from_millis(250)));
        assert_eq!(parse("5s"), Ok(Duration::from_secs(5)));
        assert_eq!(parse("2m"), Ok(Duration::from_secs(120)));
        assert_eq!(parse("1h"), Ok(Duration::from_secs(3600)));
        // Zero is legal — what it MEANS is the field's business.
        assert_eq!(parse("0s"), Ok(Duration::ZERO));
        assert_eq!(parse("0ms"), Ok(Duration::ZERO));
    }

    #[test]
    fn the_junk_forms_refuse() {
        for junk in ["5sec", "10S", "10 s", "1.5s", "5", "", "s", "-3s", "+2s"] {
            assert!(parse(junk).is_err(), "'{junk}' must refuse");
        }
    }

    #[test]
    fn the_overflow_refuses() {
        // The digit count alone overflows u64…
        assert!(parse("99999999999999999999s").is_err());
        // …and so does the unit's multiplier (u64::MAX minutes
        // cannot be seconds).
        assert!(parse("18446744073709551615m").is_err());
        assert!(parse("18446744073709551615h").is_err());
    }

    #[test]
    fn the_emission_prefers_the_largest_exact_unit() {
        assert_eq!(humanize(Duration::from_secs(3600)), "1h");
        assert_eq!(humanize(Duration::from_secs(7200)), "2h");
        assert_eq!(humanize(Duration::from_secs(90)), "90s");
        assert_eq!(humanize(Duration::from_millis(2000)), "2s");
        assert_eq!(humanize(Duration::from_millis(250)), "250ms");
        assert_eq!(humanize(Duration::ZERO), "0s");
        // Exact minutes when the hours aren't exact.
        assert_eq!(humanize(Duration::from_secs(5400)), "90m");
        // Inexact units stay in plain seconds.
        assert_eq!(humanize(Duration::from_secs(3661)), "3661s");
    }

    #[test]
    fn the_emission_round_trips_through_the_parse() {
        for ms in [0u64, 250, 999, 1000, 2000, 59_490, 60_000, 3_600_000] {
            let window = Duration::from_millis(ms);
            let spoken = humanize(window);
            assert_eq!(parse(&spoken), Ok(window), "'{spoken}' must round-trip");
        }
    }

    #[test]
    fn the_raw_form_shim_speaks_both_input_forms() {
        assert_eq!(
            serde_json::from_str::<RawDuration>("3").expect("bare"),
            RawDuration(Duration::from_secs(3)),
            "the bare number is seconds"
        );
        assert_eq!(
            serde_json::from_str::<RawDuration>(r#""500ms""#).expect("humanized"),
            RawDuration(Duration::from_millis(500))
        );
        assert!(
            serde_json::from_str::<RawDuration>("-1").is_err(),
            "unsigned"
        );
        assert!(
            serde_json::from_str::<RawDuration>(r#""5""#).is_err(),
            "the unit-less string is not the grammar — the bare form is the number"
        );
        assert!(
            serde_json::from_str::<RawDuration>(r#"{"secs": 3}"#).is_err(),
            "a map is not a duration"
        );
    }

    #[test]
    fn the_opt_shim_joins_null_to_the_union() {
        // Through the shim fn itself — Option<Duration> as a TYPE
        // would ride Duration's default serde impl ({secs, nanos});
        // the shim is the config field's deserialize_with.
        let opt = |text: &str| {
            let mut de = serde_json::Deserializer::from_str(text);
            deserialize_opt(&mut de)
        };
        assert_eq!(opt("null").expect("null"), None);
        assert_eq!(opt("10").expect("bare"), Some(Duration::from_secs(10)));
        assert_eq!(
            opt(r#""2m""#).expect("humanized"),
            Some(Duration::from_secs(120))
        );
    }

    #[test]
    fn the_emission_is_always_the_humanized_string() {
        // A field carrying the shim speaks the string form (a bare
        // Duration's default serde impl would emit {secs, nanos} —
        // the whole point of the shims).
        #[derive(serde::Serialize)]
        struct Shimmed(#[serde(serialize_with = "serialize")] Duration);
        assert_eq!(
            serde_json::to_value(Shimmed(Duration::from_secs(5))).expect("serialize"),
            serde_json::json!("5s")
        );
        #[derive(serde::Serialize)]
        struct OptShimmed(#[serde(serialize_with = "serialize_opt")] Option<Duration>);
        assert_eq!(
            serde_json::to_value(OptShimmed(Some(Duration::from_secs(120)))).expect("serialize"),
            serde_json::json!("2m")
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
            serde_json::json!("^[0-9]+(ms|s|m|h)$"),
            "{leaf}"
        );
        let optional = serde_json::to_value(schema_opt(&mut SchemaGenerator::default()))
            .expect("the schema serializes");
        assert_eq!(optional["anyOf"][0], serde_json::json!({"type": "null"}));
    }

    /// THE SURVIVAL ARM IS THE LEAF: schemars applies the
    /// externally-tagged method-key wrap ITSELF around whatever a
    /// `schema_with` fn returns, so the survival variant's arm must
    /// speak the PAYLOAD (the bare leaf) — `timeout: "3s"` in the
    /// author's YAML is exactly the shape the schema validates. The
    /// first cut returned the wrapped object and double-wrapped it:
    /// the schema demanded `timeout: {timeout: "3s"}` — the LSP
    /// nudged authors into the nested shape, and the parser
    /// (correctly) refused it.
    #[test]
    fn the_survival_variant_renders_through_the_leaf_not_a_double_wrap() {
        // The attr rides on Check::Timeout (instruction.rs) — this
        // pin proves the emitted VARIANT entry in the real schema:
        // one method key, its value the bare leaf, no second nest.
        let schema_text = include_str!("../../necroproc.schema.json");
        let schema: serde_json::Value =
            serde_json::from_str(schema_text).expect("the committed schema parses");
        let variants = &schema["$defs"]["Check"]["oneOf"];
        let survival = variants
            .as_array()
            .expect("the union is anyOf")
            .iter()
            .find(|variant| {
                variant
                    .get("properties")
                    .is_some_and(|props| props.get("timeout").is_some())
            })
            .expect("the survival variant is in the union");
        let payload = &survival["properties"]["timeout"];
        assert!(
            payload.get("properties").is_none(),
            "no double wrap: the payload is a leaf, not another object: {payload}"
        );
        assert!(
            payload.get("anyOf").is_some(),
            "the payload is the duration leaf: {payload}"
        );
    }
}
