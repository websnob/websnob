---
layout: guide
title: Scheduled Jobs
description: Run work on a schedule, or in the background, without a job queue.
---

<div class="intro" markdown="1">
After reading this guide, you will know:

* How to run a function on a schedule.
* What happens when a job fails, runs long, or runs on two servers.
* How to run a job by hand.
* How to start long work from a request.
* How to test a job.
</div>

* TOC
{:toc}

## Functions, Not a Queue

Websnob has no job queue, no workers and no Redis. A job is a plain function that takes a database connection, and the server runs it on a schedule:

```rust
pub fn send_overdue_reminders_every_day(conn: &mut PgConnection) {
    reminders::send_overdue(conn).unwrap_or_else(|e| panic!("send_overdue_reminders failed: {e}"));
}
```

Most work a queue would carry, like sending reminders, recalculating totals or cleaning up old rows, fits a schedule: find everything that needs doing, and do it. A job that looks for its work in the database doesn't lose any when the server restarts.

## Scheduling a Job

List the app's jobs in `blog/src/scheduler.rs`:

```rust
use websnob::schedule::{days, every, hours, minutes, weeks};

pub fn scheduler(connection_string: &str) {
    every(hours(1), minutes(7), connection_string, crate::services::sync_prices_every_hour);
    every(days(1), hours(3), connection_string, crate::services::send_overdue_reminders_every_day);
    every(weeks(1), days(2) + hours(3), connection_string, crate::services::send_weekly_digest);
}
```

`every(period, offset, …)` runs the job once each period, `offset` after the period starts. Times are UTC, and fixed: the first job above runs at 7 minutes past every hour, whenever the server was started. The third runs on Wednesdays at 03:00, two days and three hours after the week starts on Monday.

| Period | Starts |
|---|---|
| `minutes(n)`, `hours(n)`, `days(1)` | Every n minutes or hours from midnight UTC; must divide a day |
| `weeks(n)` | Monday 00:00 UTC |
| `months(n)` | The 1st, 00:00 UTC; `months(3)` is the quarters |
| `years(1)` | January 1st, 00:00 UTC |

Call `scheduler` from the `before_serve` of your `AppState`, which the server runs once before it starts serving. Tests never call it:

```rust
impl WebsnobState for AppState {
    // ...
    fn before_serve(&self, connection_string: &str) {
        crate::scheduler::scheduler(connection_string);
    }
}
```

Pass a named function, not a closure. Its name identifies the job in logs and monitoring, and names the lock that keeps two servers from running it at once. Every closure in one function has the same name, so two closures would share a lock and skip each other's runs.

## Failures, Overlaps and Several Servers

**A failed job** signals its failure by panicking. The panic is caught, logged and reported to monitoring, and the job runs again at its next time. One bad run never stops the schedule.

**A long run** never overlaps the next. If a run is still going when its next time comes, that time is skipped.

**Several servers** run the same schedule, but each run happens once: a job takes a PostgreSQL advisory lock before it starts, and a server that can't get the lock skips that run.

**A missed run** isn't caught up. If the server is down when a job is due, it runs next time. That includes a deploy: the app restarts, and a daily job due during the restart waits a whole day, so schedule daily and weekly jobs away from the times you usually deploy. So write jobs that can run late or twice without harm, by working from what the database says still needs doing.

With monitoring configured, every job is reported with its schedule, so you're alerted when a job fails or stops running. See [Monitoring]({{ '/guides/monitoring.html' | relative_url }}).

## Running a Job by Hand

To run a job now, for example after deploying a fix to it, add a small binary that runs it with `run_now`:

```rust
// blog/src/bin/run_job.rs
use websnob::schedule::run_now;

fn main() {
    let job = std::env::args().nth(1).expect("Usage: run_job <job>");
    let url = websnob::db::database().connection_string();

    let finished = match job.as_str() {
        "reminders" => run_now(&url, blog::services::send_overdue_reminders_every_day),
        other => panic!("Unknown job '{other}'"),
    };
    if !finished {
        std::process::exit(1);
    }
}
```

Then run it on a server:

```
$ websnob run --env prod run_job reminders
```

`run_now` takes the same lock as the schedule, so it never runs alongside a scheduled run of the same job.

## Long Work From a Request

Some work starts with a user, but takes longer than a request may: an export of a million rows, say. Start it with `run_in_background`, and answer right away:

```rust
pub fn create(State(source): State<ConnSource>, auth: Auth<User>, mut conn: DbConn) -> Result<Response, AppError> {
    let new_export = NewExport { owner_id: auth.id, ..Default::default() };
    auth.permit_verb(&new_export, Verb::Create)?;
    let export = new_export.create(&mut conn)?;
    let export_id = export.id;
    websnob::db::run_in_background(&source, &mut conn, "export_books", move |conn| {
        exports::build(export_id, conn);
    });
    Ok(Json(export).into_response())
}
```

The work runs on a thread and connection of its own, and is logged and monitored like a scheduled job. It isn't queued anywhere, so a restart in the middle loses it: record what it's working on in the database, as an export records its status, so a scheduled job can find work that was cut off; see [Exports and Downloads]({{ '/guides/exports.html' | relative_url }}). The page then polls until the result is ready; see `data-poll` in [Frontend Without a Framework]({{ '/guides/frontend.html' | relative_url }}).

In tests, the work runs right away, on the test's own connection, so the test can check its result straight after the request.

## Testing a Job

A job is a function that takes a connection, so a test calls it with the test's connection:

```rust
#[tokio::test]
async fn test_reminders_are_sent_once() {
    let mut app = TestApp::new().await;
    let loan = NewLoan { due_on: yesterday(), ..Default::default() }.create(&mut app.conn()).unwrap();

    send_overdue_reminders_every_day(&mut app.conn());
    send_overdue_reminders_every_day(&mut app.conn());

    assert_eq!(reminders_for(loan.id, &mut app.conn()), 1);
}
```

Run it twice, as here, to check that it's safe to run twice. Freeze the clock to test what it does on a given day; see [Testing Time]({{ '/guides/testing-time.html' | relative_url }}).
