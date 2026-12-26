//! Wall-clock helpers: epoch milliseconds for `/processes` uptime and the
//! daemon timestamps (RFC 3339 at second precision).
//! Formatting and calendar math are jiff's job — these are one-line
//! adapters pinning OUR contract: second-precision truncation, and no
//! uptime for a clock behind the epoch.

use jiff::Timestamp;
use jiff::tz::TimeZone;

/// Milliseconds since the Unix epoch, or `None` before 1970 (a clock
/// behind the epoch has no meaningful uptime either).
pub fn epoch_ms(now: Timestamp) -> Option<u64> {
    u64::try_from(now.as_millisecond()).ok()
}

/// Operation and freeze timestamps always use UTC.
pub fn iso8601_utc(now: Timestamp) -> String {
    banner_stamp(now, TimeZone::UTC)
}

pub(crate) fn banner_stamp(now: Timestamp, zone: TimeZone) -> String {
    let local = now.to_zoned_datetime(zone);
    let pattern = if local.offset() == jiff::tz::Offset::UTC {
        "%Y-%m-%dT%H:%M:%SZ"
    } else {
        "%Y-%m-%dT%H:%M:%S%:z"
    };
    local.strftime(pattern).to_string()
}

#[cfg(test)]
mod tests {
    use super::banner_stamp;
    use super::epoch_ms;
    use super::iso8601_utc;
    use jiff::Timestamp;
    use jiff::tz::TimeZone;

    #[test]
    fn banner_timezone_uses_the_offset_at_the_instant() {
        for (zone, instant, expected) in [
            (
                "Asia/Bangkok",
                "2026-12-21T11:05:34.999Z",
                "2026-12-21T18:05:34+07:00",
            ),
            (
                "Asia/Kathmandu",
                "2026-12-31T19:00:00Z",
                "2027-01-01T00:45:00+05:45",
            ),
            (
                "America/New_York",
                "2026-03-08T06:59:59Z",
                "2026-03-08T01:59:59-05:00",
            ),
            (
                "America/New_York",
                "2026-03-08T07:00:00Z",
                "2026-03-08T03:00:00-04:00",
            ),
            (
                "Europe/London",
                "2026-12-21T11:05:34Z",
                "2026-12-21T11:05:34Z",
            ),
        ] {
            assert_eq!(
                banner_stamp(instant.parse().unwrap(), TimeZone::get(zone).unwrap()),
                expected
            );
        }
    }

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
