---
layout: guide
title: The Websnob Way
description: The ideas behind Websnob, and the trade-offs it makes on purpose.
---

<div class="intro" markdown="1">
After reading this guide, you will know:

* What Websnob optimizes for, and what it deliberately doesn't.
* The trade-offs Websnob makes for you, and why.
</div>

* TOC
{:toc}

## Optimize for the Feedback Loop

Most frameworks compete on requests per second. But the database is almost always the bottleneck, not the web server, and web servers scale horizontally.

What matters is how long you wait to learn whether your change works. A Websnob application can run 100,000 integration tests in under 20 seconds on a laptop, so you run the whole suite on every change. [How the Tests Are So Fast]({{ '/guides/fast-tests.html' | relative_url }}) explains how.

## Prefer Boring CRUD

Most screens in a business application create, read, update or delete something, so that is Websnob's default shape: resources with the seven standard actions.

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
```

When something doesn't fit, look for the resource hiding in it: logging in is creating a `session`. Add background jobs or events only when CRUD can't do the job. Even then, a scheduled function that runs at a fixed time often does, with no job queue to run.

## Synchronous by Default

Handlers are plain, blocking functions. Websnob runs them on a thread pool, so you never write `async` or `.await`.

```rust
pub fn show(Path(id): Path<i64>, auth: Auth<User>, mut conn: DbConn) -> Result<impl IntoResponse, AppError> {
    let book = books::table.find(id).first::<Book>(&mut *conn)?;
    auth.permit(&book)?;
    Ok(Json(book))
}
```

Async would handle more concurrent requests, but Diesel is synchronous and the database limits throughput first.

## Don't Mock the Database

A test that mocks the database tests the mock. Websnob tests run against real PostgreSQL, and because each test is a rolled-back transaction on a shared pool, that costs almost nothing.

## Test from the Outside In

Tests use your application like a user does:

```rust
app.login("user")
   .get("/books/new").await
   .fill_input("title", "Dune")
   .click_button("Create").await;

assert!(app.has_text("Book created."));
```

Because tests only know URLs, form fields and page text, you can restructure everything behind them without changing them. Pagesnob, the test browser, also checks that every link and form on a page leads to a real route.

Each test sends its forms as JSON or as form data, picked at random, so the suite covers both without writing every test twice. Time is an input too: code reads the time from `websnob::clock::now()`, which a test can freeze.

## Keep JavaScript to a Minimum

JavaScript is hard to maintain and test, and most CRUD screens don't need it. Pages are rendered on the server, and a small script that ships with Websnob handles navigation and form submission. Because the framework owns that script, Pagesnob can mirror exactly what it does, and tests stay fast without losing fidelity. When a page needs more, add a small static JavaScript file for it; never inline scripts in templates.

## Let the Compiler Do the Work

Diesel checks queries against the schema at compile time, and forms deserialize into typed, validated structs. Every error the compiler catches is a test you don't have to write.

## Revocable Over Fast

The session is an encrypted cookie, but the signed-in account is loaded and its `session_epoch` checked on every request. That costs a query, but signing out revokes every copy of the cookie at once, which a self-contained token like a JWT can't offer.

## Make the Safe Path the Only Path

Behind the `ensure_permissions_checked` layer, every handler must check permissions, or its response is replaced with a 403. The rules live in one `permit_model!` block, one arm per model, and a handler checks the record it loaded against them:

```rust
websnob::permit_model! {
    (auth: &User) {
        Book(book) => (book.owner_id == auth.id).then_some(All),
    }
}

auth.permit(&book)?;
```

Forgetting a check isn't a security hole waiting to be found. It's a failing test.

The same idea runs through the rest of Websnob's security. Request timeouts and headers that stop other sites from framing your pages are always on, and release builds add host header validation, HTTPS with HSTS, and secure cookies. Writes sent from another site are refused by their `Origin` header, with no CSRF tokens to thread through forms. A cookie set without the `Secure` flag gets it added, and a warning is logged.

## Every Failure Is Reported

A failure nobody hears about can't be fixed. A query that runs too long is cancelled and reported with its SQL. A request that waits too long for a database connection fails and is reported, instead of hanging until it times out. On API routes, even a 422 for a malformed request is reported, so a broken client shows up in your monitoring, not only in its own error messages.

## Prod Runs What You Tested

`websnob deploy` refuses to run with uncommitted changes, so every deploy is a commit. For an app with staging, it builds once and deploys there; `websnob promote` then copies the binary, static files and secrets that staging runs to production, rather than building again. If the app has a load test, each deploy and promote ends by running it against the live server as a smoke test.

## Convention Over Configuration

Every application has the same layout: `migrations/`, `views/`, `static/`, `secrets.encrypted`. So the `websnob` CLI can create, migrate and deploy any application without being told where things are, and `websnob.toml` holds only what can't be guessed, such as your server's SSH user.

## What Websnob Is Not For

Websnob is probably the wrong choice for:

* real-time applications, like chat or multiplayer games,
* squeezing the most throughput out of every server,
* rich client-side applications, where most logic lives in the browser.
