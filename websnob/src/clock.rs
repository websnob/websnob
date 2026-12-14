use chrono::{DateTime, NaiveDateTime, Utc};
use chrono_tz::Tz;

tokio::task_local! {
    pub static NOW: DateTime<Utc>;
}

/// Returns the current time, or the mocked time if `NOW` is set.
pub fn now() -> DateTime<Utc> {
    NOW.try_with(|dt| *dt).unwrap_or_else(|_| Utc::now())
}

/// Parses a naive datetime string (e.g. "2025-03-15T10:00:00") in the given timezone and returns UTC.
pub fn to_utc(naive: &str, timezone: &str) -> DateTime<Utc> {
    let tz: Tz = timezone.parse().expect("valid timezone");
    let naive_dt =
        NaiveDateTime::parse_from_str(naive, "%Y-%m-%dT%H:%M:%S").expect("valid datetime format");
    naive_dt
        .and_local_timezone(tz)
        .single()
        .expect("unambiguous local time")
        .with_timezone(&Utc)
}
