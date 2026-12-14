---
layout: guide
title: Seed Data
description: Fill the development, test and production databases with the records they need.
---

<div class="intro" markdown="1">
After reading this guide, you will know:

* The four kinds of seed, and when each one runs.
* How to give tests an account for each kind of user.
* How to load large or one-off data without slowing down a deploy.
</div>

* TOC
{:toc}

## Four Seeds

Seeds live in `blog/src/seeds/`, one function each:

| Seed | Runs | For |
|---|---|---|
| `dev_seed` | When you run `websnob seed` | Example data to click around in while developing |
| `test_seed` | Once per test connection, before the first test | The accounts and sessions tests sign in as |
| `prod_seed` | On every start in production and staging | Records the app can't work without |
| `manual` seeds | When you run them by hand | Large or one-off imports |

Each one is plain Rust: it inserts records with Diesel, on the connection it's given. Code they share, like building realistic example records, goes in `seeds/shared.rs`.

A new app starts smaller: `dev_seed` is in `blog/src/seeds.rs`, and the test seed is the `seed` function in `blog/src/test_config.rs`. Turn `seeds.rs` into a folder when you add the others.

## Development

`websnob seed` runs the app's `seed` binary, which calls `dev_seed` on the development database:

```rust
#[cfg(debug_assertions)]
fn main() {
    let database_url = websnob::secrets::get("DATABASE_URL");
    let mut conn = PgConnection::establish(&database_url).expect("Failed to connect to database");
    blog::seeds::dev_seed(&mut conn);
}
```

`dev_seed` is only compiled into debug builds, so it can never run against production. To start from a clean database:

```bash
$ websnob reset
$ websnob seed
```

`reset` drops the development schema and rebuilds it from `schema.sql`.

## Tests

Tests run in parallel, each on one of the pool's connections. `test_seed` runs once for each connection, with its index, and creates that connection's own accounts and sessions:

```rust
pub fn test_seed(conn: &mut PgConnection, index: usize) {
    let password_hash = websnob::bcrypt::hash("password");

    let user = diesel::insert_into(users::table)
        .values(&NewUser { username: &format!("user-{index}"), password_hash: &password_hash })
        .get_result::<User>(conn)
        .expect("Failed to seed test user");

    diesel::insert_into(sessions::table)
        .values(&NewSession { authable_id: user.id, authable_type: "User", token: &format!("user-token-{index}") })
        .execute(conn)
        .expect("Failed to seed test session");
}
```

`app.login("user")` then signs the test in with the session token `user-token-{index}`, without a request. Add an account and a session for each kind of user your app has, like `admin`, and an API token for each API client. Tests on different connections never share an account, so they can't change each other's data.

Keep the test seed to what most tests need. Records a single test needs, it creates itself; see [Testing Websnob Applications]({{ '/guides/testing.html' | relative_url }}).

## Production

Run `prod_seed` from the `before_serve` of your `AppState`, which the server calls once on every start, before it serves:

```rust
fn before_serve(&self, database_url: &str) {
    if matches!(websnob::secrets::env(), Env::Prod | Env::Staging) {
        let mut conn = PgConnection::establish(database_url).expect("Failed to connect to database");
        crate::seeds::prod_seed(&mut conn);
    }
}
```

Use it for what the app can't work without, like the first administrator:

```rust
pub fn prod_seed(conn: &mut PgConnection) {
    diesel::insert_into(admins::table)
        .values(&NewAdmin { email: "admin@blog.example".into(), password_hash: websnob::bcrypt::hash(&websnob::secrets::get("ADMIN_PASSWORD")) })
        .on_conflict(admins::email)
        .do_update()
        .set(admins::password_hash.eq(excluded(admins::password_hash)))
        .execute(conn)
        .expect("Failed to upsert admin");
}
```

Because it runs on every start, it must:

* **Be idempotent.** Upsert with `on_conflict`, or check first, so running it twice changes nothing.
* **Be fast.** The app doesn't serve requests until it's done.
* **Read passwords from the [secrets]({{ '/guides/secrets.html' | relative_url }})**, never from the code.

## Large and One-Off Data

An import of a city's map data, or a year of example records for a demo, is too slow for `prod_seed`. Put it in `seeds/manual/`, and run it with a binary of its own:

```rust
fn main() {
    let database_url = websnob::secrets::get("DATABASE_URL");
    let seed_name = std::env::args().nth(1).expect("Usage: manual_seed <seed_name>");
    let mut conn = PgConnection::establish(&database_url).expect("Failed to connect to database");

    match seed_name.as_str() {
        "demo_library" => blog::seeds::manual::demo_library(&mut conn),
        other => panic!("Unknown seed '{other}'"),
    }
}
```

Locally, run it with `cargo run --bin manual_seed demo_library`. On a server, build it for the server's target, then run it in the app's container:

```bash
$ cargo build --release -p blog --bin manual_seed --target x86_64-unknown-linux-musl
$ websnob run --env staging manual_seed demo_library
```

See the [Command-Line Reference]({{ '/guides/cli.html' | relative_url }}).
