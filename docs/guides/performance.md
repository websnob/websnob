---
layout: guide
title: Performance
description: Find what's slow, which is almost always the database, and make it fast.
---

<div class="intro" markdown="1">
After reading this guide, you will know:

* Where a Websnob app spends its time.
* How to find a slow query.
* How to keep pages fast as tables grow to millions of rows.
* How to load-test an app.
</div>

* TOC
{:toc}

## The Database Is the Bottleneck

Websnob doesn't try to be the fastest web server. Its handlers are synchronous, on a thread pool, with at most 8 database connections per server. When the web servers are too slow, you can add more; you can't do that with the database.

So almost every performance problem is a query: one that reads too many rows, or one that runs once per row.

## Finding Slow Queries

With [monitoring]({{ '/guides/monitoring.html' | relative_url }}) on, every request is timed with each of its queries, so the slowest pages, and the queries that make them slow, are listed for you.

To find out why a query is slow, read its plan with `EXPLAIN ANALYZE` on a copy of real data (`websnob psql --env staging`), and add the index it's missing. [Querying]({{ '/guides/querying.html' | relative_url }}) covers indexes, counting and searching on large tables.

To feel a slow network while you build, not after you ship, add the `simulated_latency` layer, which delays every request by 200 to 400 ms, at the end of `router` in `blog/src/router.rs`, for development only:

```rust
let router = default_middleware(router, domain, APP.error_page);
if cfg!(all(debug_assertions, not(test))) {
    router.layer(middleware::from_fn(websnob::middlewares::simulated_latency))
} else {
    router
}
```

## One Query, Not One per Row

Loading a list, then each row's related records one by one, makes a page of 50 books run 51 queries. Load the related records for the whole page in one query instead, with `eq_any`, and group them in Rust. See [Associations]({{ '/guides/associations.html' | relative_url }}).

## Lists and Totals

Paginate every list; see [Querying]({{ '/guides/querying.html' | relative_url }}). A page of 10 rows from an index is fast however large the table.

Totals are harder: summing a year of rows reads a year of rows. When a page needs totals over millions of rows, keep a summary table, with a row per day and category, and read that instead:

1. Whatever writes the source rows marks the days it touched as dirty, in the same transaction.
2. A [scheduled job]({{ '/guides/scheduled-jobs.html' | relative_url }}) recalculates the dirty days every minute.

The summary is never more than a minute behind, and a page reads hundreds of rows instead of millions.

Do the summing in SQL, with `GROUP BY`, rather than loading the rows into Rust and adding them up there.

## Work That Takes Long

Anything that can't finish in a few seconds, like an export or a recalculation, doesn't belong in a request. Run it in the background and let the page poll, or run it as a scheduled job. A request is cut off after 30 seconds, and a query after 20. See [Exports and Downloads]({{ '/guides/exports.html' | relative_url }}).

## Load Testing

Add a `blog_load_tests` crate to the workspace, with a [Goose](https://book.goose.rs) load test that signs in and visits your main pages. Run it against staging to see how many users the app handles:

```
$ cargo run --release -p blog_load_tests -- --host https://staging.blog.example --users 50 --run-time 5m
```

Every deploy also runs it for 10 seconds with 2 users, as a smoke test: a deploy that breaks a main page, or makes it much slower, fails right away. The smoke test passes no `--host`, only `WEBSNOB_ENV`, so the load test finds the host itself, from the environment's `DOMAIN`. Read it with the `websnob_cli` crate, which reads the secrets without pulling in the database driver:

```toml
[dependencies]
goose = "0.18"
websnob_cli = { version = "0.3", default-features = false }
tokio = { version = "1", features = ["rt-multi-thread", "macros"] }
```

```rust
#[tokio::main]
async fn main() -> Result<(), GooseError> {
    let host = format!("https://{}", websnob_cli::get("DOMAIN"));
    GooseAttack::initialize()?
        .set_default(GooseDefault::Host, host.as_str())?
        .register_scenario(
            scenario!("Browse books")
                .register_transaction(transaction!(sign_in).set_on_start())
                .register_transaction(transaction!(books)),
        )
        .execute()
        .await?;
    Ok(())
}
```

`--host` on the command line still wins over the default.
