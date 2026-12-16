use chrono::{DateTime, Duration, NaiveDate, NaiveDateTime, NaiveTime, TimeZone};
use chrono_tz::Tz;

pub trait NaiveDateExt {
    /// Midnight (00:00:00) starting this date in `timezone`.
    fn start_of_day_in(&self, timezone: Tz) -> DateTime<Tz>;
}

impl NaiveDateExt for NaiveDate {
    fn start_of_day_in(&self, timezone: Tz) -> DateTime<Tz> {
        midnight(*self, timezone)
    }
}

/// The first instant of `date` in `timezone`: its local midnight. Most zones have exactly one every
/// day; where a date has two this is the first. Where it has none, the clocks jumped over it, and
/// the day starts when they did: the first instant whose local time is on or after that midnight.
/// If the whole date was skipped (a zone moving across the date line), that's the next day's
/// start, so the date has no instants.
fn midnight(date: NaiveDate, timezone: Tz) -> DateTime<Tz> {
    let midnight = date.and_time(NaiveTime::MIN);
    timezone
        .from_local_datetime(&midnight)
        .earliest()
        .unwrap_or_else(|| first_instant_from(midnight, timezone))
}

/// The first instant whose local time in `timezone` is `local` or later, for a `local` the clocks
/// skipped. Found by halving: offsets are within a day of UTC, so two days either side of `local`
/// read as UTC bracket it. Near the ends of the representable dates, where they don't fit, UTC's
/// reading of `local` will do.
fn first_instant_from(local: NaiveDateTime, timezone: Tz) -> DateTime<Tz> {
    let two_days = Duration::days(2);
    let (Some(before), Some(after)) = (
        local.checked_sub_signed(two_days),
        local.checked_add_signed(two_days),
    ) else {
        return timezone.from_utc_datetime(&local);
    };
    // In whole seconds, which is what clocks change on.
    let at = |seconds: i64| timezone.timestamp_opt(seconds, 0).unwrap();
    let (mut before, mut after) = (before.and_utc().timestamp(), after.and_utc().timestamp());
    while after - before > 1 {
        let middle = before + (after - before) / 2;
        if at(middle).naive_local() >= local {
            after = middle;
        } else {
            before = middle;
        }
    }
    at(after)
}

pub trait DateTimeExt {
    /// Returns the last microsecond of the previous day (23:59:59.999999).
    fn end_of_previous_day(&self) -> DateTime<Tz>;

    /// Returns midnight (00:00:00) of the next day.
    fn start_of_next_day(&self) -> DateTime<Tz>;

    /// Returns midnight (00:00:00) of the given datetime's date.
    fn start_of_day(&self) -> DateTime<Tz>;

    /// Returns the last second (23:59:59) of the given datetime's date.
    fn end_of_day(&self) -> DateTime<Tz>;
}

impl DateTimeExt for DateTime<Tz> {
    fn end_of_previous_day(&self) -> DateTime<Tz> {
        self.start_of_day() - Duration::microseconds(1)
    }

    fn start_of_next_day(&self) -> DateTime<Tz> {
        // The next date's midnight, not 24 hours on: a day the clocks change is 23 or 25 hours long.
        // The last representable date has no next; it stays, as nothing comes after it anyway.
        let next = self.date_naive().succ_opt().unwrap_or(NaiveDate::MAX);
        midnight(next, self.timezone())
    }

    fn start_of_day(&self) -> DateTime<Tz> {
        midnight(self.date_naive(), self.timezone())
    }

    fn end_of_day(&self) -> DateTime<Tz> {
        self.start_of_next_day() - Duration::seconds(1)
    }
}

#[cfg(test)]
mod tests {
    use chrono::{DateTime, NaiveDate, TimeZone, Utc};
    use chrono_tz::Tz;

    use super::{DateTimeExt, NaiveDateExt};

    fn day(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    fn utc(y: i32, m: u32, d: u32, h: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(y, m, d, h, 0, 0).unwrap()
    }

    #[test]
    fn test_a_day_starts_at_its_local_midnight() {
        let copenhagen = chrono_tz::Europe::Copenhagen;
        assert_eq!(
            day(2026, 3, 1).start_of_day_in(copenhagen),
            utc(2026, 2, 28, 23)
        );
        // The days clocks change: at 02:00 and 03:00 local time, after midnight.
        assert_eq!(
            day(2026, 3, 29).start_of_day_in(copenhagen),
            utc(2026, 3, 28, 23)
        );
        assert_eq!(
            day(2026, 3, 30).start_of_day_in(copenhagen),
            utc(2026, 3, 29, 22)
        );
        assert_eq!(
            day(2026, 10, 25).start_of_day_in(copenhagen),
            utc(2026, 10, 24, 22)
        );
        assert_eq!(
            day(2026, 10, 26).start_of_day_in(copenhagen),
            utc(2026, 10, 25, 23)
        );
        assert_eq!(
            day(2026, 7, 1).start_of_day_in(chrono_tz::America::New_York),
            utc(2026, 7, 1, 4)
        );
        assert_eq!(
            day(2026, 7, 1).start_of_day_in(chrono_tz::UTC),
            utc(2026, 7, 1, 0)
        );
    }

    #[test]
    fn test_the_next_day_starts_at_its_midnight_on_days_the_clocks_change() {
        let copenhagen = chrono_tz::Europe::Copenhagen;
        let noon = |date: NaiveDate| -> DateTime<Tz> {
            copenhagen
                .from_local_datetime(&date.and_hms_opt(12, 0, 0).unwrap())
                .unwrap()
        };
        // 23 and 25 hours long.
        assert_eq!(
            noon(day(2026, 3, 29)).start_of_next_day(),
            utc(2026, 3, 29, 22)
        );
        assert_eq!(
            noon(day(2026, 10, 25)).start_of_next_day(),
            utc(2026, 10, 25, 23)
        );
        assert_eq!(noon(day(2026, 3, 29)).start_of_day(), utc(2026, 3, 28, 23));
        let microsecond = chrono::Duration::microseconds(1);
        assert_eq!(
            noon(day(2026, 3, 30)).end_of_previous_day(),
            utc(2026, 3, 29, 22) - microsecond
        );
        assert_eq!(
            noon(day(2026, 3, 29)).end_of_day(),
            utc(2026, 3, 29, 22) - chrono::Duration::seconds(1)
        );
        assert_eq!(
            noon(day(2026, 10, 25)).end_of_day(),
            utc(2026, 10, 25, 23) - chrono::Duration::seconds(1)
        );
    }

    // The example in the Testing Time guide.
    #[test]
    fn test_santiago_started_7_september_2025_at_one() {
        let santiago: Tz = "America/Santiago".parse().unwrap();
        assert_eq!(
            day(2025, 9, 7).start_of_day_in(santiago).to_rfc3339(),
            "2025-09-07T01:00:00-03:00"
        );
    }

    #[test]
    fn test_a_date_whose_midnight_was_skipped_starts_when_the_clocks_jumped() {
        use chrono::Timelike;
        let rarotonga = chrono_tz::Pacific::Rarotonga;
        // At 00:00 on 1990-10-28 (UTC-10), Rarotonga's clocks went to 00:30 (UTC-9:30): the day
        // starts at 10:00 UTC, on its own local date - not at UTC's midnight, the 27th there.
        let start = day(1990, 10, 28).start_of_day_in(rarotonga);
        assert_eq!(start, utc(1990, 10, 28, 10));
        assert_eq!(
            (start.date_naive(), start.hour(), start.minute()),
            (day(1990, 10, 28), 0, 30)
        );
        // So the next day starts a day later, not at the same instant.
        assert_eq!(
            start.start_of_next_day(),
            utc(1990, 10, 29, 9) + chrono::Duration::minutes(30)
        );
        assert_eq!(start.end_of_previous_day().date_naive(), day(1990, 10, 27));

        // Amsterdam (Brussels's rules, in this time zone database) sprang forward from 00:00 to
        // 01:00 on 1916-05-01.
        let amsterdam = chrono_tz::Europe::Amsterdam;
        let start = day(1916, 5, 1).start_of_day_in(amsterdam);
        assert_eq!(start, utc(1916, 4, 30, 23));
        assert_eq!(
            start.naive_local(),
            day(1916, 5, 1).and_hms_opt(1, 0, 0).unwrap()
        );
    }

    #[test]
    fn test_a_skipped_date_starts_when_the_next_one_does() {
        // Kwajalein crossed the date line after 1993-08-20, skipping the 21st: the 21st has no
        // instants, so it starts and ends where the 22nd starts.
        let kwajalein = chrono_tz::Pacific::Kwajalein;
        assert_eq!(
            day(1993, 8, 21).start_of_day_in(kwajalein),
            utc(1993, 8, 21, 12)
        );
        assert_eq!(
            day(1993, 8, 22).start_of_day_in(kwajalein),
            utc(1993, 8, 21, 12)
        );
    }
}
