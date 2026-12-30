//! Short local times for the annotation list.

use jiff::civil::DateTime;
use jiff::{Timestamp, ZonedDateTime};

/// `iso` as a short time in `now`'s time zone: "14:03:25" on `now`'s day, "yesterday 14:03:25"
/// the day before, "Dec 18 14:03:25" in `now`'s year, else "2025-12-18 14:03:25". A time
/// without an offset is taken as being in that zone. Text that isn't a time comes back as
/// is, or "?" when empty.
pub fn short_time(iso: &str, now: &ZonedDateTime) -> String {
    let Some(t) = parse_time(iso, now) else {
        return if iso.is_empty() { "?" } else { iso }.to_string();
    };
    let (day, today) = (t.date(), now.date());
    let format = if day == today {
        "%H:%M:%S"
    } else if day.tomorrow().is_ok_and(|d| d == today) {
        "yesterday %H:%M:%S"
    } else if day.year() == today.year() {
        "%b %d %H:%M:%S"
    } else {
        "%Y-%m-%d %H:%M:%S"
    };
    t.strftime(format).to_string()
}

/// [`short_time`] with the current local time.
pub fn short_time_now(iso: &str) -> String {
    short_time(iso, &ZonedDateTime::now())
}

fn parse_time(iso: &str, now: &ZonedDateTime) -> Option<ZonedDateTime> {
    let tz = now.time_zone().clone();
    if let Ok(t) = iso.parse::<Timestamp>() {
        return Some(t.to_zoned_datetime(tz));
    }
    iso.parse::<DateTime>().ok()?.to_zoned_datetime(tz).ok()
}

#[cfg(test)]
mod tests {
    use jiff::tz::TimeZone;

    use super::*;

    fn now() -> ZonedDateTime {
        let tz = TimeZone::get("Europe/Berlin").unwrap();
        "2026-12-22T15:30:00"
            .parse::<DateTime>()
            .unwrap()
            .to_zoned_datetime(tz)
            .unwrap()
    }

    #[test]
    fn today_yesterday_this_year_and_older() {
        assert_eq!(short_time("2026-12-22T14:03:25+01:00", &now()), "14:03:25");
        assert_eq!(short_time("2026-12-21T14:03:25+01:00", &now()), "yesterday 14:03:25");
        assert_eq!(short_time("2026-12-08T14:03:25+01:00", &now()), "Dec 08 14:03:25");
        assert_eq!(short_time("2025-12-18T14:03:25+01:00", &now()), "2025-12-18 14:03:25");
    }

    #[test]
    fn other_offsets_are_shown_in_the_local_zone() {
        // 23:30 in New York is 05:30 the next day in Berlin.
        assert_eq!(short_time("2026-12-21T23:30:00-05:00", &now()), "05:30:00");
        assert_eq!(short_time("2026-12-21T00:30:00Z", &now()), "yesterday 01:30:00");
        // The last half hour of 2025 in UTC is already 2026 in Berlin.
        assert_eq!(short_time("2025-12-31T23:30:00+00:00", &now()), "Jan 01 00:30:00");
    }

    #[test]
    fn stored_utc_form() {
        assert_eq!(short_time("2026-12-20T05:43:42Z", &now()), "Dec 20 06:43:42");
        assert_eq!(short_time("2026-12-22T05:43:42Z", &now()), "06:43:42");
    }

    #[test]
    fn no_offset_means_local() {
        assert_eq!(short_time("2026-12-22T09:15:00", &now()), "09:15:00");
    }

    #[test]
    fn not_a_time() {
        assert_eq!(short_time("", &now()), "?");
        assert_eq!(short_time("soon", &now()), "soon");
    }
}
