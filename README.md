<img src="htmlsnob.png" align="right" alt="The htmlsnob himself" width="128" height="128">

_"A gentleman follows well-trodden paths."_

# Websnob

**Boring CRUD. Blazing feedback.**

Websnob is a Rust web framework for database-backed applications, built so the app can keep growing while working on it stays as quick as on day one.

Its tests use your app from the outside, the way a user does: they fill in forms and click buttons on the pages your app really renders, against a real PostgreSQL database. And they run like unit tests: **100,000 of them in under 20 seconds** on a laptop. So the whole suite runs on every change, however big the app gets.

- **Outside-in tests.** One test covers the route, handler, validation, database and template together.
- **Transactional.** Every test runs in a rolled-back transaction, which its handlers share.
- **Fast enough to grow.** A suite the size of GitLab's would run in under a minute, with no CI farm.
- **Synchronous code.** Handlers are plain blocking functions: no `async`, no `.await`.
- **Small.** About 5,000 lines of Rust and 350 of JavaScript, test browser included.

📖 **[Read the guides](https://websnob.github.io/websnob/guides/)**

## Outside-In Tests

A Websnob test uses your app the way a user does:

```rust
#[tokio::test]
async fn test_new_create() {
    let mut app = TestApp::new().await;

    app.login("user")
        .get("/books/new").await
        .fill_input("title", "Dune")
        .click_button("Create").await;

    assert_eq!(app.status(), 200);
    assert!(app.has_text("Book created."));
}
```

`click_button` doesn't build a request by hand. It reads the form from the HTML the server sent, with its action, method, hidden fields and current values, and submits it the way Websnob's JavaScript would in a browser. A template that drops a field, misnames an input or points a form at the wrong URL fails the test. On every page it loads, the test also checks that each link and form leads to a route that exists.

So one test covers the route, the handler, validation, the database and the template together. You write fewer tests, they catch the bugs users would see, and they keep passing when you refactor, because they only depend on what a user can see.

Outside-in tests are usually the slow ones: a browser, a server, a database to clean between tests. That's why most teams keep them few and test the rest with unit tests and mocks. Websnob makes them cheap enough to write for every page and every action.

## Transactional

Every test runs inside a database transaction that's rolled back when it ends. Nothing is committed, so there are no tables to clean and no test can leak into another.

The handlers a test calls share its connection and its transaction. A record the test creates is visible to the handler, and what the handler writes is visible to the test's assertions:

```rust
let book = NewBook { title: "Dune".into(), ..Default::default() }.create(&mut app.conn()).unwrap();

app.login("user")
    .get(&format!("/books/{}/edit", book.id)).await
    .fill_input("title", "Dune Messiah")
    .click_button("Update").await;

let updated = books::table.find(book.id).first::<Book>(&mut *app.conn()).unwrap();
assert_eq!(updated.title, "Dune Messiah");
```

No mocks and no fixtures: a real database, at almost no cost.

## Fast Enough to Grow

A test suite grows with its application. GitLab's community edition has more than 200,000 tests: too many for one machine, so they run on a farm of CI servers, with special tooling to guess which tests a change is likely to break. Nobody runs the whole suite before pushing. Developers push and wait for CI.

That's how a growing app gets slower to work on. Each feature adds tests, each test adds seconds, and the feedback loop stretches from seconds to minutes to hours. Developers start running only the tests they think matter, and bugs land in CI, in review, or in production.

Websnob is built so that doesn't happen. A test like the one above takes a few milliseconds, so a suite the size of GitLab's runs on a laptop in under a minute. Your 50th resource is tested the same way as your first, and you still run every test on every change.

It's fast because the test harness does the expensive work once, not once per test:

- The test database is rebuilt from `schema.sql` and seeded once, before the first test.
- 8 connections are opened once and shared by every test, over a Unix socket.
- The router is built once, and templates are compiled into the test binary.
- There's no server, network or browser. A request is a function call into the router, and pages are read by [Pagesnob](https://websnob.github.io/websnob/guides/pagesnob.html), a simulated browser in Rust that mirrors Websnob's JavaScript exactly.

[How the Tests Are So Fast](https://websnob.github.io/websnob/guides/fast-tests.html) has the details.

## Synchronous Code

Diesel is synchronous, and the database is the bottleneck anyway, so Websnob doesn't make you pay for `async`. Routes and handlers look like this:

```rust
Router::new().resources("/books", |r| {
    r.index(books::index)
     .new(books::new)
     .create(books::create)
     .show(books::show)
     .edit(books::edit)
     .update(books::update)
     .destroy(books::destroy)
})

pub fn create(jar: CookieJar, mut conn: DbConn, JsonOrForm(form): JsonOrForm<BookForm>) -> Result<Response, AppError> {
    form.into_new().create(&mut *conn)?;
    Ok(redirect_with_flash(jar, "/books", "Book created."))
}
```

Each handler runs on a thread pool, with Axum's async server in front of it. You get plain stack traces, `?` everywhere and no lifetimes crossing `.await` points. Websnob takes care of what usually goes wrong when sync code runs under an async server:

- The request's monitoring context and a test's frozen clock follow the handler onto its thread.
- A handler can't be cancelled, so Postgres cancels a slow query instead, and its connection goes back to the pool.
- Waiting for a connection, the slowest query and the request timeout are checked against each other when the code compiles.

Invalid input never reaches the handler: `JsonOrForm` validates the form and answers with a 422 and field-level errors. A database constraint, like a unique title, turns into a readable error the same way.

## Small

| Crate | Lines of code |
|---|---|
| `websnob`: routing, auth, sessions, permissions, flash, pagination, scheduling, secrets, monitoring, storage | ~3,900 |
| `pagesnob`: the simulated browser for tests | ~1,200 |
| `websnob.js`: navigation, forms and errors in the browser | ~350 |

Not counting tests, blank lines or comments. Websnob is a thin layer over crates you already know, Axum, Diesel, Tera and garde, so there's little of its own to learn and nothing hidden. When you want to know what it does, read the code.

## Getting Started

You need Rust, PostgreSQL, [dbmate](https://github.com/amacneil/dbmate) and the Diesel CLI. [Installing Websnob](https://websnob.github.io/websnob/guides/installing.html) covers each one on macOS, Ubuntu and Windows.

```bash
$ cargo install websnob_cli
$ websnob new blog
$ cd blog
$ cargo run      # http://localhost:3000
$ cargo test
```

A new app already has a home page, sign-in, a 404 page and a health check, with tests for all of them. [Getting Started](https://websnob.github.io/websnob/guides/getting-started.html) then walks you through adding a fully tested CRUD resource.

## More Opinions

**Optimize for the feedback loop, not the benchmark.** Most frameworks compete on requests per second. But the database is almost always the bottleneck, and web servers scale horizontally. What matters day to day is how long you wait to learn whether a change works.

**Prefer boring CRUD.** Most screens in a business application create, read, update or delete something. When a feature doesn't fit, look for the resource hiding in it: logging in is creating a session. Reach for background jobs only when CRUD can't do the job, and even then a scheduled function is often enough.

**Make the safe path the only path.** Every handler must check permissions, or its response is replaced with a 403. Forgetting a check isn't a security hole waiting to be found: it's a failing test. Host validation, HTTPS and HSTS, secure cookies, CSRF protection and timeouts are on from the start.

**Minimal JavaScript.** Pages are rendered on the server, and there's no Node.js toolchain.

**Prod runs what you tested.** `websnob deploy` refuses uncommitted changes, builds once and deploys to staging. `websnob promote` then ships the exact binary that staging runs to production.

More in [The Websnob Way](https://websnob.github.io/websnob/guides/the-websnob-way.html).

## What's Included

| | |
|---|---|
| **Routing** | Resources with the seven standard actions, on Axum |
| **Database** | PostgreSQL with Diesel, plain SQL migrations with dbmate |
| **Validation** | `garde` rules on forms, and database constraints mapped to field errors |
| **Views** | Tera templates and layouts, reloaded live in development and embedded in release builds |
| **Frontend** | Fetch-based navigation and form submission in one small script, styled with Tailwind CSS and DaisyUI |
| **Auth** | Database sessions and bearer tokens, with permission rules in one place |
| **Testing** | `TestApp` and Pagesnob, a frozen clock for time-dependent code, and route checking |
| **Background work** | Scheduled functions, with no job queue to run |
| **Files** | Uploads straight to cloud storage, and downloads from a small CSV to millions of rows |
| **Translations** | TOML files |
| **Secrets** | Per-environment settings in an encrypted file committed to your repository |
| **Operations** | Deploys, promotes, logs, dumps and restores, error reporting and slow-query monitoring |

## Is Websnob Right for You?

Websnob is a good fit for business applications: admin tools, dashboards, internal systems and other database-backed CRUD apps, where correctness and the speed of development matter more than raw throughput.

It's probably the wrong choice for real-time applications like chat or multiplayer games, for squeezing the most throughput out of every server, or for rich client-side applications.

Choosing between Rust frameworks? [Websnob Compared](https://websnob.github.io/websnob/guides/comparison.html) sets it next to Loco, Rwf and Laravel for Rust.

## This Repository

| Crate | What it is |
|---|---|
| [`websnob`](websnob/) | The framework |
| [`websnob_macros`](websnob_macros/) | Its procedural macros |
| [`pagesnob`](pagesnob/) | The simulated browser for tests |
| [`websnob_build`](websnob_build/) | Helpers for an app's `build.rs` |
| [`websnob_cli`](websnob_cli/) | The `websnob` command: new apps, databases, secrets and deploys |
| [`demo`](demo/), [`demo_models`](demo_models/) | The template app `websnob new` copies |
| [`docs`](docs/) | The website and guides |

To work on the framework itself, see [Contributing to Websnob](https://websnob.github.io/websnob/guides/contributing.html).

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT), at your option.
