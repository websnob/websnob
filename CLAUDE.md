# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository. App-specific guidance lives in each app's own `<app>/CLAUDE.md`.

## Project Overview

Websnob is a Rust CRUD framework optimized for fast test execution (100k integration tests in <20s). It uses synchronous code, database-backed auth, and minimal JavaScript. The philosophy: optimize for developer feedback loops, not web server throughput—the DB is always the bottleneck.

## My instructions

When implementing handlers, always look in @demo/src/handlers/items.rs to see how to implement things (or the app's own `src/handlers/items.rs` if it has one). Also make the same kinds of tests, and ensure all endpoints are tests. Do not implement stress tests (REPEATS, seq_macro) in other handlers, they are only needed for the items handler.)

Only ever add one-line comments, never a comment spanning several lines.
Always use timestamp with timezone, never without.
For the current time always use `websnob::clock::now()`, never `Utc::now()`: it returns the mocked time when a test has frozen the clock, so code that reaches for `Utc::now()` cannot be tested against a fixed time.
For local day boundaries (a day's midnight, the next day's, the end of the previous one) use the helpers in websnob/src/date_ext.rs (`NaiveDateExt::start_of_day_in`, `DateTimeExt::start_of_day`, `start_of_next_day`, ...), never your own midnight arithmetic: adding 24 hours is wrong on days the clocks change.
Always use SQL:2003 identity columns (`BIGINT GENERATED ALWAYS AS IDENTITY`) for primary keys, never SERIAL/BIGSERIAL.
DO NOT modify schema.sql directly, from project root use `dbmate up` to update schema.sql
DO NOT modify schema.rs directly, from project root, use `diesel print-schema --config-file <app>_models/diesel.toml > <app>_models/src/schema.rs`
No need to apply the migrations to the test database, the test suite does it automatically before running tests.

Do not attempt to verify your implementation by checking in a real browser - ask me to do this for you if needed.

You can assume postgres is running locally on `psql -h 127.0.0.1 -d websnob_dev -c "select 1"` should work.

Never add <script> tags to Tera templates, always use static js files (`<app>/static/*` for an app, websnob/static/* for the framework).

Both websnob/static/websnob.js and pagesnob implement the same mechanisms, kept in lockstep since pagesnob exists specifically to mirror websnob.js's behavior for tests.

Any helper methods in handlers that are not actual routes should be prefixed with an underscore. Helpers should be short - otherwise we need to move inline in a router methods, or to a shared service.

Keep the framework crates (`websnob`, `websnob_macros`, `websnob_build`, `websnob_cli`, `pagesnob`, `demo`, `demo_models`) free of any app's names and domain vocabulary: they are open source, the apps are not. Use `myapp`/`app` and generic examples (users, items) instead.

## Deploying

Deploys go through the `websnob` CLI (`cargo run -q -p websnob_cli -- [--project <app>] deploy`). It works for any app in the workspace by convention; each app's optional `<app>/websnob.toml` sets only the SSH user and key, whether it has staging, and the build target. See websnob_cli/README.md for the conventions.

## Architecture

**Framework crates:**
- `websnob/`, `websnob_macros/` — the framework (static files for it in `websnob/static/`)
- `pagesnob/` — HTML parsing library for integration tests
- `websnob_build/` — dependency-free helpers for apps' `build.rs` (`websnob_build::git_hash()`)
- `websnob_cli/` — the `websnob` CLI: deploys, secrets, databases
- `demo/`, `demo_models/` — the template app `websnob new <name>` copies (search/replaces `demo` with the name); keep it free of other words containing "demo". After changing it or websnob's API, run `cargo test -p websnob_cli`: it checks `websnob new` still makes an app that compiles and passes its tests (the first run takes minutes)

Apps live next to them as `<app>/` (Axum + Diesel + Tera) and `<app>_models/` (data models and Diesel schema), each with its own CLAUDE.md.

**Key design decisions:**
- **Sync-first**: Handlers are blocking (Diesel is sync). They run on a thread pool via `spawn_blocking`. Do not make handlers async.
- **Connection pooling**: `DbConn` extractor manages pooled (prod) or slot-based (test) connections. Max 8 connections.
- **Templates**: Tera with live reload in debug, embedded via `include_dir` in release. Views in `<app>/views/`.
- **Frontend**: Vanilla JS fetch-based navigation (HTMX-like), Tailwind CSS + DaisyUI vendored in each app's `static/vendor/`.

## Testing Patterns

Tests use a shared connection pool (8 slots) with per-test transaction rollback for isolation. The `seq_macro` crate generates repeated test variants for stress testing.

```rust
let app = TestApp::new().await; // db conn, app with seeded test user
let resp = app.login().get("/items").await;   // `login` Sets session cookie, `get` make a HTTP request
assert_eq!(resp.status, 200);
```

`TestApp::new()` picks a form-body encoding (JSON or form-urlencoded) at random per test, so the suite covers both server paths. This means a failure on one path shows up only ~50% of runs. To make it deterministic, pin the transport with `PAGESNOB_ENCODING=json` or `PAGESNOB_ENCODING=form` (the failing test name + that env var reproduces the exact run). When changing form deserialization, run both explicitly.

## Adding a New Resource

1. Create migration in `<app>/migrations/` (timestamp-prefixed `.sql`)
2. Add model in `src/models/` with `garde::Validate` derive
3. Add handler in `src/handlers/` with CRUD actions
4. Register routes in `src/router.rs` using the resource DSL
5. Add constraint mappings in `src/app_error.rs`
6. Create Tera templates in `views/<resource>/`

## Secrets System

Settings live in each app's `<app>/secrets.encrypted` (committed, TOML once decrypted), encrypted with a `MASTER_KEY` file (gitignored) found in the app's folder or a parent. Top-level keys are base/dev values; `[test]`, `[prod]`, `[staging]` sections override per environment.

**Reading in Rust:** `websnob::secrets::get("KEY")` — never use `std::env::var` for app settings.

**Changing secrets:** run `cargo run -q -p websnob_cli -- [--project <app>] secrets edit` (opens `$EDITOR`, re-encrypts on exit, like `rails credentials:edit`), commit `secrets.encrypted`. To read them, use `secrets decrypt`.

Never commit MASTER_KEY or a decrypted copy of the secrets.

## Conventions

- Models are singular (`Item`, `User`, `Session`)
- Validation errors return 422 with field-level messages
- Auth: session-based with 64-char hex tokens stored in DB (revokable)
- Security defaults are always on: host validation, HSTS, secure cookies, CORS, timeouts
