//! Periodic jobs at fixed UTC wall-clock times.
//!
//! A job runs every `period`, `offset` past the start of each period. A period of a day or less is
//! a fixed duration counted from the Unix epoch, and must divide a day so it lines up with midnight
//! UTC. Weeks, months and years are calendar periods, starting Monday 00:00, the 1st 00:00 and
//! January 1st 00:00 UTC. Several of them are counted from the first such start on or after the
//! epoch - Monday 1970-01-05, January 1970 and 1970 - so `months(3)` is the quarters and
//! `weeks(2)` falls on the same alternate Mondays whenever the server starts:
//!
//! ```ignore
//! every(hours(1),  minutes(7),         url, my_job); // 10:07, 11:07, 12:07 ... UTC
//! every(days(1),   hours(3),           url, my_job); // 03:00 UTC daily
//! every(weeks(1),  days(2) + hours(3), url, my_job); // Wednesdays 03:00 UTC
//! every(weeks(2),  none(),             url, my_job); // every other Monday, 00:00 UTC
//! every(months(1), hours(3),           url, my_job); // the 1st of every month, 03:00 UTC
//! every(months(3), none(),             url, my_job); // January, April, July and October 1st
//! every(years(1),  days(31),           url, my_job); // February 1st, 00:00 UTC
//! ```
//!
//! When the server was started has no effect on when a job runs. A slot that passes while the
//! server is down is skipped, not caught up, so jobs should be idempotent.

use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Datelike, NaiveDate, TimeDelta, Utc};
use diesel::dsl::sql;
use diesel::prelude::*;
use diesel::sql_types::{Bool, Text};

use crate::monitoring_backend::{self, IntervalUnit, JobSchedule};

const DAY: Duration = Duration::from_secs(24 * 60 * 60);

/// No offset: the job runs right at the start of each period.
pub const fn none() -> Duration {
    Duration::ZERO
}

pub const fn minutes(n: u64) -> Duration {
    Duration::from_secs(n * 60)
}

pub const fn hours(n: u64) -> Duration {
    Duration::from_secs(n * 60 * 60)
}

pub const fn days(n: u64) -> Duration {
    Duration::from_secs(n * 24 * 60 * 60)
}

pub const fn weeks(n: u32) -> Period {
    Period::Weeks(n)
}

pub const fn months(n: u32) -> Period {
    Period::Months(n)
}

pub const fn years(n: u32) -> Period {
    Period::Years(n)
}

/// How often a job runs. A `Duration` converts into `Fixed`; calendar periods come from `weeks`,
/// `months` and `years`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Period {
    /// A fixed duration that divides a day, counted from the Unix epoch.
    Fixed(Duration),
    /// Starting Monday 00:00 UTC, counted from Monday 1970-01-05.
    Weeks(u32),
    /// Starting the 1st of the month 00:00 UTC, counted from January 1970.
    Months(u32),
    /// Starting January 1st 00:00 UTC, counted from 1970.
    Years(u32),
}

impl From<Duration> for Period {
    fn from(period: Duration) -> Self {
        Period::Fixed(period)
    }
}

/// Runs `job` every `period`, `offset` past each UTC-aligned boundary, with its own fresh
/// PgConnection (not a pool slot, so a slow job never starves request handlers).
///
/// A fixed `period` must divide a day evenly, and `offset` must fall inside every period - under
/// 7 days a week, 28 days a month (so it exists even when February is among them) and 365 days a
/// year; anything else panics at startup. A yearly offset is counted in days from January 1st, so
/// past February 28th it lands a calendar day earlier in leap years.
///
/// Pass a named `fn`, not a closure: its type name is the job's identity in logs and in the
/// advisory lock that keeps two server instances from running the same slot. All closures in one
/// function share a type name, so they would share a lock and skip each other.
///
/// Runs of the same job never overlap; a run that overruns its next slot fires at the slot after.
pub fn every<F>(
    period: impl Into<Period>,
    offset: Duration,
    connection_string: &str,
    job: F,
) -> tokio::task::JoinHandle<()>
where
    F: Fn(&mut PgConnection) + Send + Sync + 'static,
{
    let period = period.into();
    validate(period, offset);
    let name = std::any::type_name::<F>();
    let schedule = job_schedule(period);
    let url = connection_string.to_string();
    let job = Arc::new(job);
    tracing::info!(job = name, ?period, ?offset, "scheduled");

    tokio::spawn(async move {
        loop {
            // Read the wall clock every time round, so neither drift nor long runs accumulate.
            let next = next_after(period, offset, Utc::now());
            tokio::time::sleep((next - Utc::now()).to_std().unwrap_or_default()).await;

            let (url, job) = (url.clone(), job.clone());
            let result = tokio::task::spawn_blocking(move || {
                with_connection(name, &url, |conn| {
                    run_locked(name, schedule, conn, |conn| job(conn));
                })
            })
            .await;
            if let Err(e) = result {
                tracing::error!(job = name, "scheduled job failed: {e}");
            }
        }
    })
}

/// Runs a job given to [`every`] right away, on this thread and a connection of its own, under the
/// same advisory lock as its scheduled runs: so it never overlaps one, and is skipped if one is in
/// progress. Returns whether the job ran and finished (see [`run_locked`]); a failed connection is
/// logged and counts as not finished.
pub fn run_now<F>(connection_string: &str, job: F) -> bool
where
    F: FnOnce(&mut PgConnection),
{
    let name = std::any::type_name::<F>();
    let mut finished = false;
    with_connection(name, connection_string, |conn| {
        finished = run_locked(name, None, conn, job)
    });
    finished
}

/// Runs `job` once, right away, on a thread and connection of its own: the one-off counterpart to
/// [`every`], for work that has to outlive the request that starts it. It runs and reports like a
/// scheduled run (monitored as a job in the current request's trace; panics caught and logged)
/// but takes no advisory lock and has no schedule to be checked against.
pub fn run_once<F>(name: &str, connection_string: &str, job: F)
where
    F: FnOnce(&mut PgConnection) + Send + 'static,
{
    let (name, url) = (name.to_string(), connection_string.to_string());
    let context = monitoring_backend::current_context();
    std::thread::spawn(move || {
        monitoring_backend::run_in_context(context, || {
            with_connection(&name, &url, |conn| {
                run_logged(&name, None, || job(conn));
            })
        })
    });
}

/// Each run gets a fresh connection rather than a pool slot, so a slow job never starves request
/// handlers.
fn with_connection(name: &str, url: &str, run: impl FnOnce(&mut PgConnection)) {
    match PgConnection::establish(url) {
        Ok(mut conn) => run(&mut conn),
        Err(e) => tracing::error!(job = name, "could not connect to database: {e}"),
    }
}

/// Runs `job` as a monitored job (see [`monitoring_backend::run_job`]), logging its start and
/// finish, and logs a panic rather than raising it, so one bad run never takes down the schedule
/// or thread running it.
///
/// Returns whether the job finished: false if it panicked, which is how a job signals failure.
fn run_logged(name: &str, schedule: Option<JobSchedule>, job: impl FnOnce()) -> bool {
    tracing::info!(job = name, "started");
    match monitoring_backend::run_job(name, schedule, job) {
        Ok(()) => {
            tracing::info!(job = name, "finished");
            true
        }
        // Already reported as a panic, hence the `panic` field (see `Monitoring::tracing_layer`).
        Err(panic) => {
            tracing::error!(job = name, panic = %panic_message(&*panic), "panicked");
            false
        }
    }
}

/// The message a panic was raised with, from the payload `catch_unwind` returns.
pub fn panic_message(panic: &(dyn std::any::Any + Send)) -> String {
    panic
        .downcast_ref::<&str>()
        .map(|s| s.to_string())
        .or_else(|| panic.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "non-string panic payload".to_string())
}

/// Runs `job` once on `conn` if no other session holds this job's advisory lock, as a monitored
/// and logged run (see [`run_logged`]) so one bad run never stops the schedule. Monitoring only
/// hears from the instance that took the lock, so a run is checked in once.
///
/// The lock is session-level, so it is released explicitly - also after a panic - rather than with
/// a transaction. Returns whether the job ran and finished: false when another session holds the
/// lock, or the job panicked - which is how a job signals failure. Both are logged, with why.
pub fn run_locked<F>(
    name: &str,
    schedule: Option<JobSchedule>,
    conn: &mut PgConnection,
    job: F,
) -> bool
where
    F: FnOnce(&mut PgConnection),
{
    let locked = diesel::select(
        sql::<Bool>("pg_try_advisory_lock(hashtext(")
            .bind::<Text, _>(name)
            .sql("))"),
    )
    .get_result::<bool>(conn);
    match locked {
        Ok(true) => {}
        Ok(false) => {
            tracing::info!(job = name, "skipped: already running elsewhere");
            return false;
        }
        Err(e) => {
            tracing::error!(job = name, "could not take advisory lock: {e}");
            return false;
        }
    }

    let finished = run_logged(name, schedule, || job(&mut *conn));

    let unlocked = diesel::select(
        sql::<Bool>("pg_advisory_unlock(hashtext(")
            .bind::<Text, _>(name)
            .sql("))"),
    )
    .get_result::<bool>(conn);
    if let Err(e) = unlocked {
        tracing::error!(job = name, "could not release advisory lock: {e}");
    }
    finished
}

fn validate(period: Period, offset: Duration) {
    let (limit, reason) = match period {
        Period::Fixed(period) => {
            assert!(
                period.as_secs() > 0 && period.subsec_nanos() == 0,
                "period must be a whole number of seconds"
            );
            assert!(
                DAY.as_secs() % period.as_secs() == 0,
                "period {period:?} must divide a day evenly; use weeks, months or years for longer periods"
            );
            assert!(
                offset < period,
                "offset {offset:?} must be smaller than period {period:?}"
            );
            return;
        }
        Period::Weeks(n) => (7 * n as u64, "7 days a week"),
        Period::Months(n) => (28 * n as u64, "28 days a month, so it exists in February"),
        Period::Years(n) => (365 * n as u64, "365 days a year"),
    };
    let limit = days(limit);
    assert!(
        limit > Duration::ZERO,
        "period {period:?} must be at least 1"
    );
    assert!(
        offset < limit,
        "offset {offset:?} must be smaller than {} days, {reason}",
        limit.as_secs() / DAY.as_secs()
    );
}

/// `period` as an interval in its largest whole unit, for monitoring to check runs against.
/// `None` below a minute; such a job is still monitored, just without a schedule.
fn job_schedule(period: Period) -> Option<JobSchedule> {
    use IntervalUnit::{Day, Hour, Minute, Month, Week, Year};
    let (every, unit) = match period {
        Period::Fixed(fixed) => match fixed.as_secs() {
            s if s % DAY.as_secs() == 0 => (s / DAY.as_secs(), Day),
            s if s % 3600 == 0 => (s / 3600, Hour),
            s if s % 60 == 0 => (s / 60, Minute),
            _ => return None,
        },
        Period::Weeks(n) => (n.into(), Week),
        Period::Months(n) => (n.into(), Month),
        Period::Years(n) => (n.into(), Year),
    };
    Some(JobSchedule { every, unit })
}

/// The first slot strictly after `now`.
fn next_after(period: Period, offset: Duration, now: DateTime<Utc>) -> DateTime<Utc> {
    let Period::Fixed(fixed) = period else {
        // The slot in the period containing `now`, or else the one in the period after.
        let offset = TimeDelta::from_std(offset).expect("validated offsets are representable");
        let k = calendar_index(period, now);
        let slot = calendar_start(period, k) + offset;
        return if slot > now {
            slot
        } else {
            calendar_start(period, k + 1) + offset
        };
    };
    let (period, offset) = (fixed.as_secs() as i64, offset.as_secs() as i64);
    let k = (now.timestamp() - offset).div_euclid(period) + 1;
    DateTime::from_timestamp(k * period + offset, 0).expect("next slot is a representable time")
}

/// Monday 1970-01-05, the first week start on or after the Unix epoch.
fn first_monday() -> NaiveDate {
    NaiveDate::from_ymd_opt(1970, 1, 5).expect("1970-01-05 is a date")
}

/// Which calendar period, counting from 1970, contains `now`.
fn calendar_index(period: Period, now: DateTime<Utc>) -> i64 {
    let today = now.date_naive();
    match period {
        Period::Weeks(n) => (today - first_monday()).num_days().div_euclid(7 * n as i64),
        Period::Months(n) => {
            ((today.year() as i64 - 1970) * 12 + today.month0() as i64).div_euclid(n as i64)
        }
        Period::Years(n) => (today.year() as i64 - 1970).div_euclid(n as i64),
        Period::Fixed(_) => unreachable!("fixed periods are counted in seconds"),
    }
}

/// Midnight UTC starting calendar period `k`, counting from 1970.
fn calendar_start(period: Period, k: i64) -> DateTime<Utc> {
    let first_day = match period {
        Period::Weeks(n) => first_monday() + TimeDelta::days(7 * n as i64 * k),
        Period::Months(n) => {
            let month = k * n as i64;
            let year = 1970 + month.div_euclid(12);
            NaiveDate::from_ymd_opt(year as i32, month.rem_euclid(12) as u32 + 1, 1)
                .expect("the 1st is a date")
        }
        Period::Years(n) => NaiveDate::from_ymd_opt(1970 + (k * n as i64) as i32, 1, 1)
            .expect("January 1st is a date"),
        Period::Fixed(_) => unreachable!("fixed periods are counted in seconds"),
    };
    first_day
        .and_hms_opt(0, 0, 0)
        .expect("midnight is a time")
        .and_utc()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> DateTime<Utc> {
        s.parse().unwrap()
    }

    #[test]
    fn test_hourly_with_offset() {
        let next = |now| next_after(hours(1).into(), minutes(7), at(now));
        assert_eq!(next("2026-01-01T10:06:59Z"), at("2026-01-01T10:07:00Z"));
        assert_eq!(next("2026-01-01T10:07:00Z"), at("2026-01-01T11:07:00Z"));
        assert_eq!(next("2026-01-01T10:07:00.5Z"), at("2026-01-01T11:07:00Z"));
        assert_eq!(next("2026-01-01T23:30:00Z"), at("2026-01-02T00:07:00Z"));
    }

    #[test]
    fn test_daily_with_offset() {
        let next = |now| next_after(days(1).into(), hours(3), at(now));
        assert_eq!(next("2026-01-01T02:00:00Z"), at("2026-01-01T03:00:00Z"));
        assert_eq!(next("2026-01-01T04:00:00Z"), at("2026-01-02T03:00:00Z"));
    }

    #[test]
    fn test_no_offset() {
        let next = |now| next_after(minutes(15).into(), none(), at(now));
        assert_eq!(next("2026-01-01T10:00:00Z"), at("2026-01-01T10:15:00Z"));
        assert_eq!(next("2026-01-01T10:44:59Z"), at("2026-01-01T10:45:00Z"));
    }

    #[test]
    fn test_valid_schedules() {
        validate(hours(1).into(), minutes(7));
        validate(days(1).into(), hours(23));
        validate(hours(6).into(), minutes(90));
    }

    #[test]
    #[should_panic(expected = "must be smaller than period")]
    fn test_offset_not_below_period() {
        validate(hours(1).into(), hours(1));
    }

    #[test]
    #[should_panic(expected = "must divide a day evenly")]
    fn test_period_not_dividing_day() {
        validate(minutes(7).into(), none());
    }

    #[test]
    #[should_panic(expected = "must divide a day evenly")]
    fn test_weekly_period() {
        validate(days(7).into(), none());
    }

    #[test]
    fn test_weekly() {
        // 2026-01-07 is a Wednesday.
        let next = |now| next_after(weeks(1), days(2) + hours(3), at(now));
        assert_eq!(next("2026-01-05T00:00:00Z"), at("2026-01-07T03:00:00Z"));
        assert_eq!(next("2026-01-07T02:59:59Z"), at("2026-01-07T03:00:00Z"));
        assert_eq!(next("2026-01-07T03:00:00Z"), at("2026-01-14T03:00:00Z"));
        assert_eq!(
            next("2026-01-11T23:59:59Z"),
            at("2026-01-14T03:00:00Z"),
            "Sunday is the end of the week"
        );
        assert_eq!(
            next("2025-12-31T12:00:00Z"),
            at("2026-01-07T03:00:00Z"),
            "across a year boundary"
        );
    }

    #[test]
    fn test_monthly() {
        let next = |now| next_after(months(1), hours(3), at(now));
        assert_eq!(next("2026-01-01T02:00:00Z"), at("2026-01-01T03:00:00Z"));
        assert_eq!(next("2026-01-01T03:00:00Z"), at("2026-02-01T03:00:00Z"));
        assert_eq!(next("2026-12-15T00:00:00Z"), at("2027-01-01T03:00:00Z"));

        // The 28th exists in every month, February included.
        let next = |now| next_after(months(1), days(27), at(now));
        assert_eq!(next("2026-01-30T00:00:00Z"), at("2026-02-28T00:00:00Z"));
        assert_eq!(next("2026-02-28T00:00:00Z"), at("2026-03-28T00:00:00Z"));
    }

    #[test]
    fn test_yearly() {
        let next = |now| next_after(years(1), days(31), at(now));
        assert_eq!(next("2026-01-15T00:00:00Z"), at("2026-02-01T00:00:00Z"));
        assert_eq!(next("2026-02-01T00:00:00Z"), at("2027-02-01T00:00:00Z"));

        // Counted in days from January 1st, so past February a leap year lands a day earlier.
        let next = |now| next_after(years(1), days(59), at(now));
        assert_eq!(next("2027-01-01T00:00:00Z"), at("2027-03-01T00:00:00Z"));
        assert_eq!(next("2028-01-01T00:00:00Z"), at("2028-02-29T00:00:00Z"));
    }

    #[test]
    fn test_every_other_week() {
        // Counted from Monday 1970-01-05, the fortnights start on 2026-01-05 and 2026-01-19.
        let next = |now| next_after(weeks(2), days(1), at(now));
        assert_eq!(next("2026-01-05T00:00:00Z"), at("2026-01-06T00:00:00Z"));
        assert_eq!(next("2026-01-06T00:00:00Z"), at("2026-01-20T00:00:00Z"));
        assert_eq!(
            next("2026-01-13T00:00:00Z"),
            at("2026-01-20T00:00:00Z"),
            "the off week waits"
        );
        assert_eq!(next("2026-01-20T00:00:00Z"), at("2026-02-03T00:00:00Z"));
    }

    #[test]
    fn test_every_few_months() {
        let next = |now| next_after(months(2), days(1), at(now));
        assert_eq!(next("2026-01-01T00:00:00Z"), at("2026-01-02T00:00:00Z"));
        assert_eq!(next("2026-02-15T00:00:00Z"), at("2026-03-02T00:00:00Z"));
        assert_eq!(next("2026-11-02T00:00:00Z"), at("2027-01-02T00:00:00Z"));

        // Quarters.
        let next = |now| next_after(months(3), none(), at(now));
        assert_eq!(next("2026-02-15T00:00:00Z"), at("2026-04-01T00:00:00Z"));
        assert_eq!(next("2026-04-01T00:00:00Z"), at("2026-07-01T00:00:00Z"));
        assert_eq!(next("2026-12-31T00:00:00Z"), at("2027-01-01T00:00:00Z"));

        // An offset past the first month lands in the second.
        let next = |now| next_after(months(2), days(40), at(now));
        assert_eq!(next("2026-01-01T00:00:00Z"), at("2026-02-10T00:00:00Z"));
    }

    #[test]
    fn test_every_other_year() {
        // Counted from 1970, so the even years.
        let next = |now| next_after(years(2), none(), at(now));
        assert_eq!(next("2026-06-01T00:00:00Z"), at("2028-01-01T00:00:00Z"));
        assert_eq!(next("2027-06-01T00:00:00Z"), at("2028-01-01T00:00:00Z"));
    }

    #[test]
    fn test_valid_calendar_schedules() {
        validate(weeks(1), days(6) + hours(23));
        validate(months(1), days(27) + hours(23));
        validate(years(1), days(364));
        validate(weeks(2), days(13));
        validate(months(2), days(55));
        validate(years(2), days(729));
    }

    #[test]
    #[should_panic(expected = "must be at least 1")]
    fn test_zero_months() {
        validate(months(0), none());
    }

    #[test]
    #[should_panic(expected = "must be smaller than 7 days, 7 days a week")]
    fn test_weekly_offset_beyond_week() {
        validate(weeks(1), days(7));
    }

    #[test]
    #[should_panic(expected = "must be smaller than 28 days, 28 days a month")]
    fn test_monthly_offset_missing_from_february() {
        validate(months(1), days(28));
    }

    #[test]
    #[should_panic(expected = "must be smaller than 365 days, 365 days a year")]
    fn test_yearly_offset_beyond_year() {
        validate(years(1), days(365));
    }

    #[test]
    fn test_job_schedule_uses_the_largest_whole_unit() {
        use IntervalUnit::*;
        let interval = |period: Period| job_schedule(period).map(|s| (s.every, s.unit));
        assert_eq!(interval(hours(1).into()), Some((1, Hour)));
        assert_eq!(interval(minutes(90).into()), Some((90, Minute)));
        assert_eq!(interval(days(1).into()), Some((1, Day)));
        assert_eq!(interval(weeks(2)), Some((2, Week)));
        assert_eq!(interval(months(3)), Some((3, Month)));
        assert_eq!(interval(years(1)), Some((1, Year)));
        assert_eq!(interval(Duration::from_secs(30).into()), None);
    }

    fn test_url() -> String {
        crate::secrets::set_env(crate::secrets::Env::Test);
        let database = crate::db::database();
        crate::db::find_or_create_database(&database);
        database.connection_string()
    }

    /// `run_locked` only takes advisory locks, so a plain connection to the test database will do.
    fn test_conn() -> PgConnection {
        PgConnection::establish(&test_url()).unwrap()
    }

    #[test]
    fn test_run_locked_runs_and_releases_lock() {
        let mut conn = test_conn();
        let mut runs = 0;
        assert!(run_locked("test_job", None, &mut conn, |_| runs += 1));
        // Released after the first run, so a second run takes it again.
        assert!(run_locked("test_job", None, &mut conn, |_| runs += 1));
        assert_eq!(runs, 2);
    }

    fn test_run_now_job(_: &mut PgConnection) {}

    #[test]
    fn test_run_now_runs_and_releases_lock() {
        let url = test_url();
        assert!(run_now(&url, test_run_now_job));
        // Takes the lock `every` would, named after the job's type, and releases it.
        let mut conn = test_conn();
        let name = std::any::type_name_of_val(&test_run_now_job);
        assert!(run_locked(name, None, &mut conn, |_| {}));
    }

    #[test]
    fn test_run_now_reports_a_failed_connection() {
        assert!(!run_now("postgres://127.0.0.1:1/none", test_run_now_job));
    }

    #[test]
    fn test_run_locked_survives_panic() {
        let mut conn = test_conn();
        assert!(!run_locked(
            "test_panicking_job",
            None,
            &mut conn,
            |_| panic!("boom")
        ));
        // The lock was released despite the panic.
        let mut ran = false;
        assert!(run_locked("test_panicking_job", None, &mut conn, |_| ran = true));
        assert!(ran);
    }
}
