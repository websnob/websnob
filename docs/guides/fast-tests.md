---
layout: guide
title: How the Tests Are So Fast
description: Where the time goes in a slow test suite, and what Websnob does instead.
---

<div class="intro" markdown="1">
After reading this guide, you will know:

* Why a test suite's speed decides how far an app can grow.
* Where a typical web test suite spends its time.
* What Websnob does once, before the first test.
* How tests share database connections and still stay isolated.
* How to keep your own tests fast.
</div>

* TOC
{:toc}

## Why Speed Matters

A test suite grows with its application. The community edition of GitLab has more than 200,000 tests. That is too many to run on one machine, so they run on many servers in CI, and nobody runs the whole suite before pushing a change. GitLab even built special tooling, [Crystalball](https://gitlab.com/gitlab-org/ruby/gems/crystalball), to guess which tests a change is most likely to break and run those first.

That's what happens when tests are slow: past a certain size, the suite becomes the bottleneck of development. A developer pushes and waits for CI, instead of knowing in seconds whether a change works.

Websnob aims to keep that from happening. At 100,000 tests in under 20 seconds, a Websnob app with as many tests as GitLab runs them all on a laptop in under a minute. It can grow without its tests slowing development down: you run every test on every change, with no CI farm and no guessing which tests matter.

## Where the Time Goes

The tests themselves aren't special: they load pages, submit forms and query a real PostgreSQL database. What's missing is the work around them.

In a typical web test suite, most of the time isn't spent testing. It goes on connecting to the database, cleaning tables between tests, starting a server, starting a browser, and waiting for pages to render in it. Websnob does each of these once, or not at all.

## Set Up Once

The test harness starts before the first test runs. It:

1. rebuilds the test database from `schema.sql`, in one statement batch rather than by replaying every migration,
2. opens 8 database connections,
3. runs your test seed on each one, so each has its own user,
4. builds the router.

It runs from a constructor when the test binary starts, so the setup isn't counted against whichever test happens to run first.

## Shared Connections, Rolled Back

Opening a PostgreSQL connection can take longer than a whole test. So tests don't open connections; they borrow one of the 8, and wait when all are in use.

When a test borrows a connection, Websnob begins a transaction on it. When the test ends, the transaction is rolled back and the connection goes back for the next test. Nothing is ever committed, so there are no tables to clean, and a test that fails halfway leaves nothing behind.

The handlers a test calls use the very same connection, inside the same transaction. A record the test creates is visible to the handler, and what the handler writes is visible to the test's assertions, without a commit. Work a handler would start in the background runs inline on that connection too, so its writes are rolled back with the rest.

A new app's test database is on `DATABASE_HOST = "127.0.0.1"`, over TCP, which works on every machine. A Unix socket shaves a little off every query: where PostgreSQL keeps its socket in `/tmp`, as Homebrew's does, set the `[test]` `DATABASE_HOST` to `"/tmp"`; on Ubuntu the folder is `/var/run/postgresql`. See [Secrets and Settings]({{ '/guides/secrets.html' | relative_url }}).

## No Server, No Browser

The router is built once and shared. A test hands its request straight to the router, as a function call: there's no port, no HTTP parsing and no network.

Pages are read by [Pagesnob]({{ '/guides/pagesnob.html' | relative_url }}), a simulated browser written in Rust. It parses the HTML, fills in forms and follows links and redirects, but it doesn't render, run JavaScript or wait for anything. Templates are compiled into the test binary, so no test reads them from disk.

Checking that every link on a page leads to a real route is cheap too: each one is sent to a copy of the router that answers as soon as a route matches, before any handler runs.

In tests, passwords are hashed with a low bcrypt cost, so creating and signing in users doesn't take a noticeable share of the run.

## Keeping Your Tests Fast

The harness only removes the overhead. What's left is your tests, and a few habits keep them quick:

* **Give unique values random suffixes.** Two tests inserting the same value into a unique column at the same time make the second one wait until the first one's transaction ends.
* **Never sleep.** To test something that depends on time, freeze the clock instead; see [Testing Time]({{ '/guides/testing-time.html' | relative_url }}).
* **Create only the records the test needs.** Every row is an insert.
* **Unit-test logic directly.** A calculation with many cases doesn't need a request per case.

Websnob runs at most 8 tests at once, one per connection, which keeps a run from exhausting PostgreSQL's connections while other apps use it.
