//! Every date and time the core reads, writes or computes goes through here (backed by `jiff`), so
//! the rules about time zones, odd input and the ends of the calendar live in one place.
//!
//! Days are `YYYY-MM-DD` in the time zone of the machine; stored instants are UTC.

use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Span, Timestamp, ZonedDateTime};

pub const EPOCH: Date = jiff::civil::date(1970, 1, 1);

pub fn now_ms() -> i64 {
    Timestamp::now().as_millisecond()
}

/// `2026-12-15T10:09:44.024Z`, like JS `Date.prototype.toISOString()`.
pub fn iso_ms(ms: i64) -> String {
    format!("{:.3}", Timestamp::from_millisecond(ms).unwrap_or(Timestamp::UNIX_EPOCH))
}

/// A date-time with an offset, e.g. `2026-12-15T10:09:44+07:00`.
pub fn parse_instant(s: &str) -> Option<Timestamp> {
    s.parse().ok()
}

/// `YYYY-MM-DD`, nothing after it.
pub fn parse_day(s: &str) -> Option<Date> {
    Date::strptime("%Y-%m-%d", s).ok()
}

/// The first ten characters as a day (`2026-12-15T…` counts).
pub fn leading_day(s: &str) -> Option<Date> {
    parse_day(s.get(..10)?)
}

/// `Date.parse` of JS: a date-time with an offset, or a bare day as UTC midnight.
pub fn parse_ms(s: &str) -> Option<i64> {
    if let Some(t) = parse_instant(s) {
        return Some(t.as_millisecond());
    }
    Some(days_since_epoch(parse_day(s)?) * 86_400_000)
}

pub fn days_since_epoch(d: Date) -> i64 {
    d.duration_since(EPOCH).as_hours() / 24
}

/// `n` days later (earlier when negative). Stops at the ends of the calendar, never panics.
pub fn plus_days(d: Date, n: i64) -> Date {
    Span::new()
        .try_days(n)
        .and_then(|s| d.checked_add(s))
        .unwrap_or(if n < 0 { Date::MIN } else { Date::MAX })
}

pub fn now_local() -> ZonedDateTime {
    to_local(Timestamp::now())
}

pub fn to_local(t: Timestamp) -> ZonedDateTime {
    t.to_zoned_datetime(TimeZone::system())
}

/// Midnight where the machine is. Where clocks skip midnight, the first moment of that day.
pub fn local_midnight(d: Date) -> Option<ZonedDateTime> {
    d.to_zoned_datetime(TimeZone::system()).ok()
}

/// The local day of an instant.
pub fn day_of(t: Timestamp) -> String {
    to_local(t).date().to_string()
}

/// The local time of day of an instant, "HH:MM".
pub fn hm_of(t: Timestamp) -> String {
    to_local(t).strftime("%H:%M").to_string()
}

/// `ms` later (earlier when negative), stopping at the ends of the calendar.
pub fn plus_ms(t: Timestamp, ms: i64) -> Timestamp {
    t.checked_add(SignedDuration::from_millis(ms)).unwrap_or(if ms < 0 { Timestamp::MIN } else { Timestamp::MAX })
}

/// `Wed, 16 Dec 2026 09:00:00 GMT`, as HTTP writes it.
pub fn http_date(t: Timestamp) -> String {
    t.strftime("%a, %d %b %Y %H:%M:%S GMT").to_string()
}

pub fn parse_http_date(s: &str) -> Option<Timestamp> {
    jiff::fmt::rfc2822::parse(s).ok().map(|z| z.timestamp())
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn instants_like_javascript() {
        assert_eq!(iso_ms(1_796_342_400_123), "2026-12-04T00:00:00.123Z");
        assert_eq!(iso_ms(1_796_342_400_000), "2026-12-04T00:00:00.000Z");
        assert_eq!(iso_ms(-1), "1969-12-31T23:59:59.999Z");
        assert_eq!(iso_ms(i64::MAX), "1970-01-01T00:00:00.000Z");
        assert_eq!(parse_ms("2026-12-04"), Some(1_796_342_400_000));
        assert_eq!(parse_ms("2026-12-04T07:00:00+07:00"), Some(1_796_342_400_000));
        for bad in ["", "nope", "2026-02-30", "2026-12-04x", "2026-12-04T07:00:00", "2026-02-30T00:00:00Z"] {
            assert_eq!(parse_ms(bad), None, "{bad}");
        }
    }

    #[test]
    fn days_and_the_ends_of_the_calendar() {
        let d = |s| parse_day(s).unwrap();
        assert_eq!(plus_days(d("2028-02-28"), 1).to_string(), "2028-02-29");
        assert_eq!(plus_days(d("2026-12-31"), 1).to_string(), "2027-01-01");
        assert_eq!(plus_days(d("2026-01-01"), -1).to_string(), "2025-12-31");
        assert_eq!(plus_days(d("2026-01-01"), i64::MAX), Date::MAX);
        assert_eq!(plus_days(d("2026-01-01"), i64::MIN), Date::MIN);
        assert_eq!(plus_ms(Timestamp::now(), i64::MAX), Timestamp::MAX);
        assert_eq!(leading_day("2026-12-15T10:00:00Z"), parse_day("2026-12-15"));
        assert_eq!(leading_day("2026-12"), None);
        assert_eq!(parse_day("2026-02-29"), None);
    }

    #[test]
    fn http_dates() {
        let t = parse_http_date("Wed, 16 Dec 2026 09:00:00 GMT").unwrap();
        assert_eq!(t.to_string(), "2026-12-16T09:00:00Z");
        assert_eq!(http_date(t), "Wed, 16 Dec 2026 09:00:00 GMT");
        assert_eq!(parse_http_date("soon"), None);
    }

    /// Daylight saving: the day and the length of the day follow the zone, not a fixed offset.
    #[test]
    fn daylight_saving() {
        let ny = TimeZone::get("America/New_York").unwrap();
        let day = |s: &str| parse_instant(s).unwrap().to_zoned_datetime(ny.clone()).date().to_string();
        assert_eq!(day("2026-03-08T04:59:00Z"), "2026-03-07"); // EST, UTC-5
        assert_eq!(day("2026-03-09T03:59:00Z"), "2026-03-08"); // EDT, UTC-4
        assert_eq!(day("2026-03-09T04:00:00Z"), "2026-03-09");
        // Clocks skip midnight here: the day still has a start.
        let beirut = TimeZone::get("Asia/Beirut").unwrap();
        let z = parse_day("2026-03-29").unwrap().to_zoned_datetime(beirut).unwrap();
        assert_eq!((z.date().to_string().as_str(), z.hour()), ("2026-03-29", 1));
    }

    proptest! {
        #[test]
        fn a_day_survives_the_round_trip(n in -700_000i64..2_900_000) {
            let d = plus_days(EPOCH, n);
            prop_assert_eq!(days_since_epoch(d), n);
            prop_assert_eq!(parse_day(&d.to_string()), Some(d));
            prop_assert_eq!(local_midnight(d).map(|z| z.date()), Some(d));
        }

        #[test]
        fn odd_text_never_panics(s in "\\PC{0,40}") {
            let _ = (parse_ms(&s), leading_day(&s), parse_http_date(&s));
        }
    }
}
