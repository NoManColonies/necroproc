//! Wall-clock helpers: epoch milliseconds for `/processes` uptime and the
//! §4 spawn-separator timestamp (ISO-8601 UTC at second precision).
//! Formatting and calendar math are jiff's job (§14) — these are one-line
//! adapters pinning OUR contract: second-precision truncation, and no
//! uptime for a clock behind the epoch.

use jiff::Timestamp;
use jiff::tz::TimeZone;

/// Milliseconds since the Unix epoch, or `None` before 1970 (a clock
/// behind the epoch has no meaningful uptime either).
pub fn epoch_ms(now: Timestamp) -> Option<u64> {
    u64::try_from(now.as_millisecond()).ok()
}

/// `YYYY-MM-DDTHH:MM:SSZ` — ISO-8601 UTC at second precision, the §4
/// separator's timestamp format. Sub-second precision truncates.
pub fn iso8601_utc(now: Timestamp) -> String {
    now.to_zoned(TimeZone::UTC)
        .strftime("%Y-%m-%dT%H:%M:%SZ")
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::epoch_ms;
    use super::iso8601_utc;
    use jiff::Timestamp;

    #[test]
    fn known_instants_format_as_iso8601_utc_truncated_to_seconds() {
        let at: Timestamp = "2026-11-28T12:00:00.999Z".parse().expect("valid instant");
        assert_eq!(
            iso8601_utc(at),
            "2026-11-28T12:00:00Z",
            "sub-second precision is truncated, not rounded"
        );
    }

    #[test]
    fn a_clock_behind_the_epoch_has_no_uptime() {
        let behind: Timestamp = "1969-12-31T23:59:59Z".parse().expect("valid instant");
        assert_eq!(epoch_ms(behind), None);
        let ahead: Timestamp = "1970-01-01T00:00:01Z".parse().expect("valid instant");
        assert_eq!(epoch_ms(ahead), Some(1_000));
    }
}
