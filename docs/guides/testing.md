---
layout: guide
title: Testing Websnob Applications
description: Write integration tests that drive your app like a user, against a real database.
---

<div class="intro" markdown="1">
After reading this guide, you will know:

* How a Websnob test drives your app.
* How to create the records a test needs.
* What to test for each handler.
* How to run the tests.
* How to find slow tests, and which code no test covers.
</div>

* TOC
{:toc}

## Tests Drive the App Like a User

Most Websnob tests are integration tests. They send requests to the whole application, routes, middleware, handlers, templates and database included, and look at what a user would see:

```rust
use crate::test_config::TestApp;

#[tokio::test]
async fn test_create_book() {
    let mut app = TestApp::new().await;

    app.login("user")
        .get("/books/new").await
        .fill_input("title", "Dune")
        .click_button("Create").await;

    assert_eq!(app.status(), 200);
    assert!(app.has_text("Book created."));
}
```

The test doesn't build a request body: it loads the form, fills it in and clicks the button, the way a user does. If the form is missing a field, or its button goes to the wrong route, the test fails.

There's no server, no browser and no network. Requests go straight into the router, so a test like this one takes a few milliseconds.

## A Real Database

Tests run against PostgreSQL, not a mock, so constraints, triggers and queries behave as they do in production.

Each test runs in a transaction that's rolled back when it ends, so tests can run in parallel without seeing each other's data, and nothing needs cleaning up. Every test run rebuilds the test database from `schema.sql`, once, before the first test, so it always matches your migrations.

`app.conn()` gives the test the same connection the app uses, inside the same transaction. Use it to create records before a request, and to check them after:

```rust
let book = books::table
    .filter(books::title.eq("Dune"))
    .first::<Book>(&mut *app.conn())
    .unwrap();
assert_eq!(book.pages, 412);
```

Diesel's own methods, like `first` and `get_result`, need the connection itself, so they take `&mut *app.conn()`. A function of yours that takes `&mut PgConnection`, like a model's `create`, also accepts `&mut app.conn()`, and the guides write it that way.

## Creating Records

Give each `New` struct a `Default` with valid values, and a `create` method (see [Models and Diesel]({{ '/guides/models.html' | relative_url }})). A test then sets only the fields it cares about:

```rust
let book = NewBook { published_at: None, ..Default::default() }.create(&mut app.conn()).unwrap();
```

When a column must be unique, give each record a random value, like `format!("Book {}", rand::random::<u64>())`. Two tests inserting the same value at the same time make one wait for the other's transaction to end.

## Signing In

Before the first test, the test seed, the `seed` function in `blog/src/test_config.rs`, creates one user for each database connection the tests use. `login` signs the test in as that user without a request, with the session cookie its sign-in form would have set:

```rust
app.login("user").get("/books").await;
```

Add a seed for each kind of account your app has, like `"admin"`, and sign in as it the same way. See [Authentication]({{ '/guides/authentication.html' | relative_url }}).

`test_config.rs` also has `user(&mut app)`, the user `login("user")` signs in as, for records the test's user owns, and `other_user(&mut app)`, a new user no test signs in as, for records it mustn't reach. See [Permissions]({{ '/guides/permissions.html' | relative_url }}).

## Reading the Response

The test follows redirects, so after a form is saved, `app` holds the page the user ends up on.

| Method | What it tells you |
|---|---|
| `status()` | The response status |
| `has_text(text)` | Whether the page shows the text |
| `has_link(text)`, `has_button(text)` | Whether the page has the link or button |
| `input_value(name)` | The value of a form field |
| `text()` | The whole body |
| `json()` | The body, parsed as JSON |

A 422 answers with the errors as JSON:

```rust
assert_eq!(app.status(), 422);
assert_eq!(app.json()["errors"][0]["message"], "Title has already been taken");
```

Every page a test loads is also checked for links and forms that lead nowhere. See [Pagesnob]({{ '/guides/pagesnob.html' | relative_url }}) for this and for every method.

## What to Test

Every route gets a test. For each handler, test:

* that it works: the page shows what it should, the record is saved;
* that it refuses invalid input, with the right message;
* that it refuses a user without permission, and lists leave out other users' records;
* that it refuses a signed-out user.

Test through the routes, not the handler functions: a test that goes through the router also covers the routes, the middleware and the templates.

Plain functions with logic of their own, like a calculation in a service, also get unit tests: ordinary `#[test]` functions next to the code, with no `TestApp`.

## Running the Tests

```
$ cargo test
```

The first test waits while the test database is rebuilt and seeded. After that, tests run in parallel, on as many database connections as the pool has.

To run some of the tests, pass part of their name:

```
$ cargo test books::
```

## Measuring Test Time

To see how long each test takes, run the tests on the nightly toolchain with `--report-time`:

```
$ rustup toolchain install nightly
$ cargo +nightly test -p blog --lib -- -Z unstable-options --report-time --shuffle
```

Each result line then ends with the test's time, so a slow test stands out. `--shuffle` runs the tests in a random order, which shows up a test that passes only after another one has run. The order's seed is printed, and `--shuffle-seed <seed>` repeats it.

A test's time includes waiting for a free database connection, so look for tests that are slow on every run, not on one.

## Coverage Reports

To see which lines no test runs, use [cargo-llvm-cov](https://github.com/taiki-e/cargo-llvm-cov):

```
$ cargo install cargo-llvm-cov
$ rustup component add llvm-tools-preview
$ cargo llvm-cov -p blog
```

It runs the tests and prints, for each file, the share of its lines and functions they ran. To see the lines themselves, open an HTML report:

```
$ cargo llvm-cov -p blog --open
```

Because tests go through the router, coverage includes the routes, middleware and handlers each test passes through. A handler with uncovered lines usually has a case nobody tested, like a refused permission or an invalid form.

## More on Testing

* [How the Tests Are So Fast]({{ '/guides/fast-tests.html' | relative_url }}): what happens under the hood.
* [Pagesnob]({{ '/guides/pagesnob.html' | relative_url }}): filling in forms, clicking, and reading pages.
* [Testing Time]({{ '/guides/testing-time.html' | relative_url }}): freezing the clock.
* [Flaky Tests and Encodings]({{ '/guides/flaky-tests.html' | relative_url }}): why a test can fail only some of the time, and how to reproduce it.
