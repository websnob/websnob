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
| `test_seed` | Once per test connection, before the first test | The accounts tests sign in as |
| `prod_seed` | On every start in production and staging | Records the app can't work without |
| `manual` seeds | When you run them by hand | Large or one-off imports |

Each one is plain Rust: it inserts records with Diesel, on the connection it's given. Code they share, like building realistic example records, goes in `seeds/shared.rs`.

A new app starts smaller: `dev_seed` is in `blog/src/seeds.rs`, and the test seed is the `seed` function in `blog/src/test_config.rs`. Turn `seeds.rs` into a folder when you add the others.

## Development

`websnob seed` runs the app's `seed` binary, which calls `dev_seed` on the development database:

```rust
fn main() {
    websnob::db::seed_main(blog::seeds::dev_seed);
}
```

`seed_main` connects to the development database and runs the seed. In a release build it refuses, and exits with an error, so `dev_seed` can never run against production. To start from a clean database:

```bash
$ websnob reset
$ websnob seed
```

`reset` drops the development schema and rebuilds it from `schema.sql`.

## Tests

Tests run in parallel, each on one of the pool's connections. `test_seed` runs once for each connection, with its index, and creates that connection's own accounts:

```rust
pub fn test_seed(conn: &mut PgConnection, index: usize) {
    let password_hash = websnob::bcrypt::hash(SEED_PASSWORD);
    NewUser { username: &format!("user-{index}"), password_hash: &password_hash }
        .create(conn)
        .expect("Failed to seed test user");
}
```

The `seed` function in `test_config.rs` is what the tests call, so once `test_seed` has moved to `seeds/`, that function only calls it:

```rust
fn seed(conn: &mut PgConnection, index: usize) {
    crate::seeds::test_seed(conn, index);
}
```

Next to it, `sign_in` says which seeded account each name in `app.login(name)` is:

```rust
fn sign_in(conn: &mut PgConnection, index: usize, name: &str) -> SignIn {
    assert_eq!(name, "user", "the test seed has only `user`");
    let user = users::table.filter(users::username.eq(format!("user-{index}"))).select(User::as_select()).first(conn).unwrap();
    SignIn::of(&user)
}
```

`app.login("user")` then puts a session cookie signed in as `user-{index}` on the test's requests, without a request of its own. Add an account for each kind of user your app has, like `admin`, with its name in `sign_in`, and an API token for each API client. Tests on different connections never share an account, so they can't change each other's data.

Keep the test seed to what most tests need. Records a single test needs, it creates itself; see [Testing Websnob Applications]({{ '/guides/testing.html' | relative_url }}).

## Production

Run `prod_seed` from the `before_serve` of your `AppState`, which the server calls once on every start, before it serves:

```rust
use diesel::{Connection, PgConnection};
use websnob::secrets::Env;

fn before_serve(&self, connection_string: &str) {
    if matches!(websnob::secrets::env(), Env::Prod | Env::Staging) {
        let mut conn = PgConnection::establish(connection_string).expect("Failed to connect to database");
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
    let connection_string = websnob::db::database().connection_string();
    let seed_name = std::env::args().nth(1).expect("Usage: manual_seed <seed_name>");
    let mut conn = PgConnection::establish(&connection_string).expect("Failed to connect to database");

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
