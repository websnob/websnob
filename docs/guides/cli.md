---
layout: guide
title: Command-Line Reference
description: Every websnob command, what it does, and where to read more.
---

<div class="intro" markdown="1">
After reading this guide, you will know:

* Every command the `websnob` CLI has.
* Which environments each command works on.
* Where each command is covered in depth.
</div>

* TOC
{:toc}

## Choosing the App and Environment

Run `websnob` from anywhere in the workspace. It acts on the workspace's `default-members` app, or on the one named with `--project` or `WEBSNOB_PROJECT`:

```bash
$ websnob --project shop deploy
```

The environments are `dev` and `test` locally, and `prod` on a server, plus `staging` when `websnob.toml` turns it on. A command that takes `--env` asks for one when you leave it out, unless there's only one to choose. Commands that work on the local database too call it `local`: it's the same database as `dev`, the name `secrets exec dev` uses, seen from your machine rather than from a server. See [Multiple Apps in One Workspace]({{ '/guides/multiple-apps.html' | relative_url }}).

`websnob help <command>` shows every option of a command.

## Creating an App

| Command | What it does |
|---|---|
| `websnob new <name>` | Copies the `demo` template to a new app and its models crate, with a new `MASTER_KEY` and settings. Outside a workspace, it makes `<name>/` a workspace and git repository of its own; at a workspace's root, it adds the app there. Uses the workspace's own `demo/` if it has one, otherwise the copy built into `websnob`. See [Getting Started]({{ '/guides/getting-started.html' | relative_url }}). |

## The Local Database

| Command | What it does |
|---|---|
| `websnob reset` | Drops the development schema and rebuilds it from `schema.sql` |
| `websnob seed` | Runs the app's `seed` binary on the development database. See [Seed Data]({{ '/guides/seeds.html' | relative_url }}). |

Migrations run through dbmate, with the settings in its environment; see [Migrations]({{ '/guides/migrations.html' | relative_url }}):

```bash
$ websnob secrets exec dev -- dbmate up
```

## Databases Anywhere

These take `--env local`, `--env staging` or `--env prod`.

| Command | What it does |
|---|---|
| `websnob migrations --env <env>` | Shows which migrations have run |
| `websnob dump --env <env>` | Saves the database to `/tmp/<app>_<env>_<time>.pgdump` |
| `websnob dump --env <env> --schema-only` | Saves only the schema, as SQL you can compare with `schema.sql` |
| `websnob restore --env <env> <file>` | Loads a dump into the database, replacing what's there |
| `websnob psql --env <env>` | Opens `psql` on a server's database (`staging` or `prod` only) |

Restoring onto production asks you to type `yes restore production` first.

## Servers

These take `--env staging` or `--env prod`. See [Deploying]({{ '/guides/deploying.html' | relative_url }}).

| Command | What it does |
|---|---|
| `websnob deploy` | Builds, migrates and deploys to staging, or to production for an app without staging |
| `websnob promote` | Ships exactly what staging runs to production |
| `websnob logs --env <env> [-n 50]` | Shows the app container's latest log lines |
| `websnob restart --env <env>` | Restarts the app container |
| `websnob run --env <env> <bin> [args…]` | Copies a release binary to the server, and runs it in the app's container |

`deploy` refuses to run with uncommitted changes, so what's deployed is always a commit. `run` expects the binary in `target/<target>/release/`, so build it first:

```bash
$ cargo build --release -p blog --bin run_job --target x86_64-unknown-linux-musl
$ websnob run --env prod run_job reminders
```

## Secrets

See [Secrets and Configuration]({{ '/guides/secrets.html' | relative_url }}).

| Command | What it does |
|---|---|
| `websnob secrets edit` | Opens the settings in `$VISUAL` or `$EDITOR`, and encrypts them again when you close it |
| `websnob secrets decrypt` | Prints every setting, decrypted |
| `websnob secrets get <env> <key>` | Prints one setting for an environment |
| `websnob secrets env <env> [--export]` | Prints an environment's settings as `KEY='value'` lines |
| `websnob secrets exec <env> -- <command>` | Runs a command with an environment's settings in its environment |
| `websnob secrets init` | Creates the app's `MASTER_KEY` and first settings, unless it has both, as a fresh checkout of the Websnob repository needs for the demo |
| `websnob secrets generate-key [path]` | Writes a new `MASTER_KEY` |

Every `secrets` command also takes `--secrets-file` and `--master-key-file`, to work on files other than the app's own.
