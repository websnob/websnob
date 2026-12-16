---
layout: guide
title: Testing Time
description: Freeze the clock in tests, and handle days whose clocks change.
---

<div class="intro" markdown="1">
After reading this guide, you will know:

* Why your code reads the time from `websnob::clock::now()`.
* How a test freezes the clock.
* How the database's clock differs from yours in tests.
* How to find the start and end of a local day safely.
</div>

* TOC
{:toc}

## One Clock

Code that depends on the time, like "sessions expire after 24 hours" or "this month's payment", can only be tested if the test decides what time it is. So application code never calls `Utc::now()`. It calls:

```rust
let now = websnob::clock::now();
```

In production it returns the current time. In a test that has frozen the clock, it returns the frozen time.

## Freezing the Clock

Wrap the part of the test that should run at another time in `clock::NOW.scope`:

```rust
#[tokio::test]
async fn test_session_expires_after_a_day() {
    let mut app = TestApp::new().await;
    let tomorrow = websnob::clock::now() + chrono::Duration::hours(25);

    websnob::clock::NOW.scope(tomorrow, app.login("user").get("/books")).await;

    assert!(app.has_button("Sign in"));
}
```

Inside the scope, every call to `clock::now()` returns `tomorrow`: in the test, and in the handlers it calls. Handlers run on other threads, but Websnob carries the frozen time over to them.

To freeze the clock in an ordinary, synchronous unit test, use `sync_scope`:

```rust
let status = websnob::clock::NOW.sync_scope(christmas, || book_status(&book));
```

The test's sign-in ages with the clock too: `login("user")` signs in at the time it's called, outside the scope above, so a day later in the scope the sign-in has expired, as the test relies on. To test what a signed-in user sees weeks later, like a fine for a book returned late, call the service in a `sync_scope` instead of going through the page:

```rust
let later = websnob::clock::now() + chrono::Duration::days(30);
websnob::clock::NOW.sync_scope(later, || services::return_book(&mut app.conn(), &loan)).unwrap();
```

Tests don't sleep. To test what happens an hour later, freeze the clock an hour later.

## The Database's Clock

PostgreSQL's `now()` and column defaults like `DEFAULT now()` don't know about the frozen clock. They return the time the current transaction started.

In a test, the whole test is one transaction, so the database's `now()` returns the same time on every query, however many requests the test makes. When a test depends on a timestamp, set it from Rust with `clock::now()`, rather than leaving it to the column's default.

## Days and Time Zones

A day doesn't always last 24 hours. On the days the clocks change, it lasts 23 or 25, and in some time zones midnight itself is skipped. Code that finds the next midnight by adding 24 hours is wrong twice a year, and a test that freezes the clock on an ordinary day won't notice.

Use the helpers in `websnob::date_ext` instead:

```rust
use websnob::date_ext::{DateTimeExt, NaiveDateExt};

let start = date.start_of_day_in(tz);
let end = start.end_of_day();
let next = start.start_of_next_day();
```

Then test the days that break naive code:

```rust
#[test]
fn test_a_day_whose_midnight_was_skipped() {
    let tz: chrono_tz::Tz = "America/Santiago".parse().unwrap();
    let date = NaiveDate::from_ymd_opt(2025, 9, 7).unwrap();

    let start = date.start_of_day_in(tz);

    assert_eq!(start.to_rfc3339(), "2025-09-07T01:00:00-03:00");
}
```

In Santiago, the clocks jumped from midnight straight to 1:00 on 7 September 2025, so the day started at 1:00.

## Writing Times in Tests

To write a local time in a test without working out its UTC offset, use `clock::to_utc`:

```rust
let opening = websnob::clock::to_utc("2026-03-29T09:00:00", "Europe/Oslo");
```

It panics on a time that doesn't exist or happens twice in that time zone, so a test can't quietly pick the wrong one.
