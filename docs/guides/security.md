---
layout: guide
title: Security Defaults
description: The protections every Websnob app has, and the few things left to you.
---

<div class="intro" markdown="1">
After reading this guide, you will know:

* Which protections every app gets, with nothing to configure.
* Which of them apply only in release builds, and why.
* What's still up to you.
</div>

* TOC
{:toc}

## On by Default

Every Websnob app is wrapped in the same middleware, set up by `websnob new`. There's no setting to turn a protection off: an app that needs to do something unusual has to do it in its own code, where a reviewer sees it.

## Requests

**HTTPS only.** A request that didn't arrive over HTTPS is refused. Every response carries `Strict-Transport-Security` for two years, including subdomains, so browsers won't even try plain HTTP again.

**The right host.** A request for any host but your `DOMAIN` (or `www.` in front of it) is refused. That stops DNS rebinding, and links in emails built from a forged `Host` header.

**No cross-site writes.** A `POST`, `PUT` or `DELETE` that a browser sends from another site is refused, whether or not it carries cookies. `SameSite=Lax` cookies alone don't stop a form on another site from signing a visitor in to an account of the attacker's choosing. Clients that aren't browsers, like API clients and scripts, send no `Origin` header, and their writes pass; see [JSON APIs]({{ '/guides/json-apis.html' | relative_url }}).

**No framing by other sites.** Every response says only your own pages may put it in a frame, with `Content-Security-Policy: frame-ancestors 'self'` and `X-Frame-Options: SAMEORIGIN`, so another site can't show your app in a hidden frame and trick a user into clicking in it. `X-Content-Type-Options: nosniff` stops browsers from guessing that a file is a script. A handler that sets its own `Content-Security-Policy` keeps it.

**CORS.** Scripts on other sites can't read your responses.

**A time limit.** A request is answered with a 503 after 30 seconds (not a 408, which browsers may resend, running a write twice), and a query cancelled after 20, so a slow request can't hold a connection forever. Each timeout is reported as an error, grouped by route, so the slow endpoints show up in your monitoring. The limit is the same for every route: work that really takes longer, like a large export, runs with `run_in_background` while the page polls for the result. See [Scheduled Jobs]({{ '/guides/scheduled-jobs.html' | relative_url }}).

HTTPS, the host check and secure cookies apply only to release builds, so development works on `http://localhost`. CORS is permissive in development for the same reason. Tests usually run debug builds, where these checks are skipped. `cargo test --release` runs them against the checks: every test request carries the headers a proxy adds, `Host: localhost` and `X-Forwarded-Proto: https`, which pass when the `[test]` `DOMAIN` is `localhost`, as in a new app. For another domain, override `default_headers` in `test_config.rs`:

```rust
fn default_headers() -> Vec<(&'static str, &'static str)> {
    vec![("host", "myapp.test"), ("x-forwarded-proto", "https")]
}
```

## Sessions and Cookies

Sessions are encrypted, authenticated cookies under the `SESSION_KEY` setting, and the signed-in account is checked against its `session_epoch` on every request, so signing out revokes every copy at once. Cookies are `HttpOnly` and `SameSite=Lax`, and in release builds they're always `Secure`: if a handler sets a cookie without it, Websnob adds it, and logs a warning so you can fix the handler. See [Authentication]({{ '/guides/authentication.html' | relative_url }}).

Passwords are hashed with bcrypt.

## Your Code

**HTML is escaped.** Tera escapes every value in an `.html` template. Only `| safe` turns it off, so search for it in review.

**SQL is parameterized.** Diesel's queries send values separately from the SQL. When you write raw SQL with `sql_query`, pass values with `.bind`, never with `format!`.

**Permissions are enforced.** A handler behind `ensure_permissions_checked` that returns a page without checking a permission is refused. A new app puts every signed-in route behind it. See [Permissions]({{ '/guides/permissions.html' | relative_url }}).

**Input is validated.** `JsonOrForm` rejects a body that doesn't fit its struct, or fails its validations, before the handler runs.

## What Leaks

**Errors.** In production, a 500, including a template that fails to render, shows only "Internal error". The details go to your logs and monitoring, never to the user.

**Logs.** Request parameters are logged, except for any field whose name contains `password`, `secret` or `token`.

**Files.** Download links make the browser download a file rather than display it, so an uploaded HTML file can't run on your site. See [File Uploads and Storage]({{ '/guides/file-uploads.html' | relative_url }}).

**Secrets.** Settings are encrypted in the repository; the key never is. See [Secrets and Settings]({{ '/guides/secrets.html' | relative_url }}).

## Left to You

* Check permissions in every handler, and test that other users are refused.
* Validate what a request may change: a hidden field, like an owner id, can be edited by the user.
* Keep `MASTER_KEY` out of the repository and out of chats.
* Update dependencies: `cargo update`, then run the tests.
* Limit sign-in attempts. Websnob doesn't throttle them, so put a rate limit on `POST /session`, in Caddy or in the app, before guessing passwords becomes cheap.
* Keep `SESSION_KEY` secret and different per environment: anyone with it can sign in as anyone. Changing it signs everybody out.
* Keep database dumps private. A dump holds password hashes, and `websnob dump` writes it to `/tmp`, so on a shared machine run `chmod 600` on it, and delete it when you're done.
