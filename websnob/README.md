# websnob

A Rust CRUD framework optimized for fast feedback: 100,000 integration tests in under 20 seconds on a laptop.

- **Sync handlers.** Plain blocking functions on Axum, Diesel and Tera, run on a thread pool. No async ceremony.
- **Outside-in tests against a real database.** `TestApp` fills in forms, clicks buttons and follows redirects like a browser, against PostgreSQL. Each test runs in its own rolled-back transaction.
- **Resources, not ceremony.** Declare a resource and get the seven CRUD routes; validation errors come back as field-level 422s.
- **Permissions you can't forget.** Rules for every model live in one `permit_model!` block, and a handler that never checks them answers with a 403.
- **Revocable cookie sessions.** Encrypted cookies with no sessions table; signing out moves the account's session epoch on, ending every copy of the cookie.
- **Secure by default.** Host validation, HSTS, secure cookies, CSRF protection, CORS and timeouts are on from the start.
- **Minimal JavaScript.** Server-rendered pages with lightweight fetch-based navigation.

```rust
Router::new().resources("/items", |r| {
    r.index(items::index)
     .new(items::new)
     .create(items::create)
     .show(items::show)
     .edit(items::edit)
     .update(items::update)
     .destroy(items::destroy)
})
```

## Getting started

Install the CLI and create an app:

```bash
cargo install websnob_cli
websnob new blog
```

See the guides for installation and a full tutorial.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT), at your option.
