---
layout: guide
title: Secrets and Settings
description: Keep every setting in one encrypted, committed file, with a section per environment.
---

<div class="intro" markdown="1">
After reading this guide, you will know:

* Where settings live, and why they're committed.
* How to edit them, and override them per environment.
* How to read a setting in Rust and from the shell.
* How to keep the key safe.
</div>

* TOC
{:toc}

## One Encrypted File

All of an app's settings, from its domain to its database password, live in one file: `blog/secrets.encrypted`. It's TOML, encrypted with AES-GCM, and committed with the code.

Because it's committed, a setting changes in the same commit as the code that needs it, the history shows when it changed, and a deploy can't run new code with old settings. Because it's encrypted, the repository doesn't give the secrets away.

The key is in a file called `MASTER_KEY`, in the app's folder or one of its parents. It's never committed: `websnob new` creates it, and the workspace's `.gitignore` lists `MASTER_KEY`.

## Environments

Top-level keys are the development values. A section per environment overrides them:

```toml
DOMAIN = "localhost"
DATABASE_HOST = "127.0.0.1"
DATABASE_NAME = "blog_dev"
DATABASE_SSLMODE = "disable"
DBMATE_MIGRATIONS_DIR = "blog/migrations"
DBMATE_SCHEMA_FILE = "blog_models/src/schema.sql"

[test]
DATABASE_NAME = "blog_test"

[staging]
DOMAIN = "staging.blog.example"
DATABASE_HOST = "blog-db-staging.example.com"
DATABASE_NAME = "blog_staging"
DATABASE_USER = "blog"
DATABASE_PASSWORD = "…"
DATABASE_SSLMODE = "require"

[prod]
DOMAIN = "blog.example"
DATABASE_HOST = "blog-db-prod.example.com"
DATABASE_NAME = "blog_prod"
DATABASE_USER = "blog"
DATABASE_PASSWORD = "…"
DATABASE_SSLMODE = "require"
```

The database takes a setting per part: `DATABASE_HOST` and `DATABASE_NAME` are required, and `DATABASE_PORT`, `DATABASE_USER`, `DATABASE_PASSWORD` and `DATABASE_SSLMODE` are optional. A section only lists what differs, so `[test]` above takes its host from the top. `websnob::db::database()` reads them, and its `connection_string()` is what `PgConnection::establish` takes. `secrets exec` also gives the command a `DATABASE_URL` built from them, because dbmate and the diesel CLI only take a URL.

`websnob new` writes the development and test values, and a `[prod]` section to fill in before the first deploy. The two `DBMATE_` settings tell dbmate where the migrations and `schema.sql` are, for `secrets exec` below. Each environment has its own database, named after the app: `<app>_dev`, `<app>_test`, `<app>_staging` and `<app>_prod`.

The environments are `dev`, `test`, `staging` and `prod`. A server learns which one it is from `WEBSNOB_ENV`, which the deploy sets. Without it, an app runs as `dev`.

Tests always run as `test`, whatever `WEBSNOB_ENV` says, so a stray `WEBSNOB_ENV=prod` in your shell can't point the test suite at the production database.

## Editing

```
$ websnob secrets edit
```

This decrypts the file into your `$EDITOR`, and encrypts it again when you close it. Commit `secrets.encrypted` afterwards.

To read the settings without changing them:

```
$ websnob secrets decrypt
$ websnob secrets get prod DOMAIN
```

## Reading a Setting in Rust

```rust
let domain = websnob::secrets::get("DOMAIN");
```

`get` panics when a setting is missing, so a missing setting fails when the app starts, rather than later as an empty value. Use `try_get` for a setting that's optional.

Don't read settings with `std::env::var`. Outside tests, an environment variable with the same name wins over the file, which lets you try a different value once, like `DATABASE_NAME=… cargo run`, but the file is where settings belong.

## From the Shell

Tools like `dbmate` and `psql` read their settings from environment variables. Run them through `secrets exec`, which sets every setting for an environment as a variable, for that one command:

```
$ websnob secrets exec dev -- dbmate up
```

## Keeping the Key Safe

Anyone with `MASTER_KEY` can read every secret, in every environment. So:

* never commit it, or paste it into a chat or an issue,
* never commit a decrypted copy of the secrets,
* share it with new developers through a password manager,
* give each app its own key.

A deploy uploads the key to the app's servers, along with the encrypted file. See [Deploying]({{ '/guides/deploying.html' | relative_url }}).

To start a new app's secrets with a fresh key:

```
$ websnob secrets generate-key
$ websnob secrets edit
```
