---
layout: guide
title: Migrations
description: Change your schema with plain SQL migrations, and keep schema files in step.
---

<div class="intro" markdown="1">
After reading this guide, you will know:

* How to write and run a migration.
* How `schema.sql` and `schema.rs` follow your migrations.
* Why you never migrate the test database.
* How to check, reset, dump and restore databases with the `websnob` CLI.
</div>

* TOC
{:toc}

## Migrations Are SQL

A migration is a plain SQL file in `blog/migrations/`, run by [dbmate](https://github.com/amacneil/dbmate). There is no schema DSL to learn: what you write is what PostgreSQL runs.

```sql
-- migrate:up
CREATE TABLE books (
  id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  title TEXT NOT NULL,
  published_at TIMESTAMPTZ,
  created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
  CONSTRAINT books_title_unique UNIQUE (title)
);

-- migrate:down
DROP TABLE books;
```

The `up` section applies the change, and the `down` section undoes it.

Follow these conventions:

* Primary keys are `BIGINT GENERATED ALWAYS AS IDENTITY`, never `SERIAL` or `BIGSERIAL`.
* Time columns are `TIMESTAMPTZ`, never `TIMESTAMP` without a time zone.
* Name your constraints, like `books_title_unique`. The name is how Websnob turns a broken constraint into an error on the right form field; see [Validations]({{ '/guides/validations.html' | relative_url }}).

## Running Commands Against the Database

The database URL for each environment lives in your encrypted secrets, not in a `.env` file. `websnob secrets exec` runs a command with those secrets set as environment variables, so dbmate and Diesel know which database to use and where your files are:

```bash
$ websnob secrets exec dev -- dbmate status
```

All the dbmate and Diesel commands below run this way, from your project's folder.

## Creating a Migration

```bash
$ websnob secrets exec dev -- dbmate new create_books
Creating migration: blog/migrations/20261211093000_create_books.sql
```

The timestamp prefix keeps migrations in order. Fill in the `up` and `down` sections.

## Running Migrations

```bash
$ websnob secrets exec dev -- dbmate up
```

This applies every migration that hasn't run yet to your development database. Then it dumps the resulting schema to `blog_models/src/schema.sql`.

Next, regenerate `schema.rs`, so Diesel knows about the change:

```bash
$ websnob secrets exec dev -- sh -c 'diesel print-schema --config-file blog_models/diesel.toml > blog_models/src/schema.rs'
```

Commit all three together: the migration, `schema.sql` and `schema.rs`.

WARNING: Never edit `schema.sql` or `schema.rs` by hand. Both are generated, and your changes would be lost the next time they are.
{: .warning}

## The Test Database Looks After Itself

You never migrate the test database. Every test run rebuilds it from `schema.sql`, once, before the first test: Websnob drops its `public` schema, with every table in it, and loads `schema.sql` in one batch. As soon as `dbmate up` has updated `schema.sql`, your tests use the new schema.

This is also why `schema.sql` must be committed with each migration: it, not the migrations, is what tests and fresh databases are built from.

WARNING: Don't undo a bad `schema.sql` with `git checkout` while your migration is still uncommitted. That reverts your own changes too, and tests fail with "column does not exist". Roll back and migrate again instead.
{: .warning}

## Rolling Back

To undo the most recent migration in development, run its `down` section:

```bash
$ websnob secrets exec dev -- dbmate rollback
```

Fix the migration, then run `dbmate up` again. Rolling back is for development only: deploys only ever go forward, so once a migration has been deployed, change the schema with a new one.

## Migrations on Large Tables

dbmate runs each migration in a transaction, which is what you want almost always. Some statements refuse to run in one, like `CREATE INDEX CONCURRENTLY`, which builds an index without locking the table against writes. On a large table, that's the only safe way to add an index. Turn the transaction off for that migration:

```sql
-- migrate:up transaction:false
CREATE INDEX CONCURRENTLY books_published_at_idx ON books (published_at);

-- migrate:down transaction:false
DROP INDEX CONCURRENTLY books_published_at_idx;
```

Keep a migration like this to a single statement: without a transaction, a failure halfway leaves the rest undone.

## Checking Migration Status

`websnob migrations` lists the migrations that have run:

```bash
$ websnob migrations --env dev
20261211000001  create users
20261211000002  create sessions
20261211000003  create items
20261216000001  replace sessions with session epoch
20261211093000  create books
20261212140000  add author to books
```

`--env dev` is your development database, `blog_dev`, the one `websnob secrets exec dev` points at. `--env staging` and `--env prod` check that server's database over SSH. Without `--env`, the command asks which one you mean; the same goes for `dump` and `restore`.

## Starting Over

To throw away your development database and rebuild it from `schema.sql`, then load your seed data:

```bash
$ websnob reset
$ websnob seed
```

`reset` is quicker than running every migration from the start, and it gives you exactly the schema your tests use. `seed` runs your application's `seed` binary.

## Dumping and Restoring

`websnob dump` saves a database to a file in `/tmp`:

```bash
$ websnob dump --env dev     # your development database
$ websnob dump --env prod      # production, over SSH
```

`websnob restore` loads a dump into a database, replacing what's there:

```bash
$ websnob restore --env dev /tmp/blog_prod_2026-12-11T09:30:00.pgdump
```

Restoring a copy of production into your development database is the quickest way to reproduce a bug with real data. Restoring into production asks you to type a confirmation first.

`dump --schema-only` writes the schema in the same format as `schema.sql`, down to the list of migrations that have run. Compare the two to check that a database matches your migrations:

```bash
$ websnob dump --env prod --schema-only
$ diff /tmp/blog_prod_*.sql blog_models/src/schema.sql
```

## Migrations in Production

You don't run migrations on your servers by hand. `websnob deploy` uploads your migrations and runs `dbmate up` before starting the new version, and `websnob promote` does the same for production. See [Deploying]({{ '/guides/deploying.html' | relative_url }}).

Migrations run while the old code is still serving requests, so write migrations the old code can live with; see [Deploying]({{ '/guides/deploying.html' | relative_url }}).
