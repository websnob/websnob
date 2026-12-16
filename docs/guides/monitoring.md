---
layout: guide
title: Monitoring
description: Find out about errors, slow requests and missed jobs before your users tell you.
---

<div class="intro" markdown="1">
After reading this guide, you will know:

* What Websnob reports, and where.
* How to turn monitoring on.
* How errors, slow queries and jobs show up.
* How to test what's reported.
</div>

* TOC
{:toc}

## Every Failure Is Reported

Websnob reports to [Sentry](https://sentry.io). Once it's configured, you don't add reporting to your code:

* **Errors.** Every 500, every panic and every `tracing::error!` becomes an issue, with the request, the signed-in user and a stack trace.
* **Requests.** Every request is timed, with each database query as a span, so a slow page shows which query made it slow.
* **Jobs.** Every [scheduled job]({{ '/guides/scheduled-jobs.html' | relative_url }}) checks in when it starts and finishes, so you're alerted when one fails, or doesn't run at all.
* **Bad API input.** A 422 on an API route, behind the `report_validation_errors` layer, is reported as a warning, so a client sending you broken data shows up on your side and not only in its own logs.

## Turning It On

Add the project's DSN to your [secrets]({{ '/guides/secrets.html' | relative_url }}), for the environments you want reported:

```toml
[prod]
SENTRY_DSN = "https://…@….ingest.sentry.io/…"
```

Without `SENTRY_DSN`, monitoring is off, as it is in development and tests. Each report is tagged with its environment and with the commit it came from, so you can tell whether an error started with a deploy.

## Who It Happened To

When a request is signed in, its reports carry the user, as their account type and id, like `User:42`. Sentry then shows how many users an issue affects, and you can find every issue for one user.

Reports never carry passwords: request parameters whose names contain `password`, `secret` or `token` are redacted before they're logged or sent.

## Errors in the Browser

To report JavaScript errors too, load Sentry's browser script from your layout, and tag its reports with the same user. Put the script in `blog/static/vendor/`, next to Tailwind CSS and DaisyUI, and load it from a static file, not an inline `<script>`.

## Logs

Every failed request, with a status of 400 or more, is logged as a warning, with its method, path, status and response body. Successful requests are logged at debug level, which is off unless you turn it on with `RUST_LOG=debug`. Show a server's latest log lines with:

```
$ websnob logs --env prod
```

## Testing What's Reported

To check that something is, or isn't, reported, collect the events a request produces:

```rust
use websnob::monitoring_backend::sentry::sdk as sentry;
use websnob::monitoring_backend::sentry::testing::sentry_events;

#[tokio::test]
async fn test_invalid_input_is_reported() {
    let mut app = TestApp::new().await;
    app.set_header("authorization", format!("Bearer user-token-{}", app.index));

    let body = json!({ "title": "dune" }).to_string();
    let events = sentry_events(app.post("/api/books", body.into())).await;

    assert_eq!(events.len(), 1);
    assert_eq!(events[0].level, sentry::Level::Warning);
}
```

Nothing is sent anywhere: the events are kept for the test to look at. `sdk` is the Sentry crate websnob uses, so the app needs no dependency of its own on it.

Only what Websnob reports shows up: a request without a token is answered with a 401 and isn't reported, so the same test without the `authorization` header finds no events.
