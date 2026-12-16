---
layout: guide
title: Installing Websnob
description: Install Rust, PostgreSQL and the Websnob tools, and check that everything works.
---

<div class="intro" markdown="1">
After reading this guide, you will know:

* Which tools a Websnob application needs, and what each one is for.
* How to install them on macOS, Ubuntu or Windows.
* How to check that your setup works.
* How to keep Websnob and its tools up to date.
</div>

* TOC
{:toc}

## What You Need

A Websnob application is a Rust program that talks to a PostgreSQL database. Besides Rust and PostgreSQL, you need a few command-line tools:

| Tool | What it is for |
|------|----------------|
| **Rust** (1.88 or newer) | Compiles your application. Websnob uses the 2024 edition of Rust. |
| **PostgreSQL** | Stores your data in development, in tests and in production. |
| **PostgreSQL client tools** | `psql`, `pg_dump` and `pg_restore`, used by the `websnob` CLI to open a database shell, dump and restore. |
| **dbmate** | Runs your migrations, which are plain SQL files. |
| **Diesel CLI** | Generates Rust code (`schema.rs`) from your database schema. |
| **Websnob CLI** | Creates new applications, manages secrets and databases, and deploys. |

That's the whole list. There is no Node.js, no JavaScript bundler and no asset pipeline to install: Tailwind CSS and DaisyUI ship with your app as static files, and the little JavaScript the framework needs ships with Websnob.

NOTE: Websnob tests run against a real PostgreSQL database rather than a mock. That's why PostgreSQL is a requirement even if you only want to run the test suite.
{: .note}

## Choose Your Operating System

The steps below cover:

* **macOS**, using [Homebrew](https://brew.sh) for PostgreSQL and dbmate.
* **Ubuntu** and other Debian-based Linux distributions, using `apt`.
* **Windows**, using the Windows Subsystem for Linux (WSL).

### Windows

Websnob is developed on macOS and deployed on Linux, and we recommend that Windows users work inside WSL. Install it from an administrator PowerShell:

```powershell
PS> wsl --install --distribution Ubuntu
```

Restart your computer, open the new **Ubuntu** app, and follow the Ubuntu instructions in the rest of this guide from inside that terminal.

## Installing Rust

Install Rust with [rustup](https://rustup.rs), the official Rust installer. It works the same way on macOS and Linux:

```bash
$ curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
```

Accept the default installation, then open a new terminal so that `cargo` and `rustc` are on your `PATH`. Check that the version is 1.88 or newer:

```bash
$ rustc --version
rustc 1.94.1 (e408947bf 2026-03-25)
```

On Ubuntu you also need a C compiler and the usual build tools, which some Rust crates use:

```bash
$ sudo apt update
$ sudo apt install build-essential pkg-config
```

On macOS, the first `cargo` build may ask you to install the Xcode Command Line Tools. Say yes, or run `xcode-select --install` yourself.

## Installing PostgreSQL

Websnob is developed and tested against PostgreSQL 18. Any recent version should work, but using the same major version as production avoids surprises.

### macOS

```bash
$ brew install postgresql@18
$ brew services start postgresql@18
```

`brew services` starts PostgreSQL now and every time you log in. Homebrew creates a database superuser with the same name as your macOS user, so you can connect straight away.

Homebrew does not put the PostgreSQL client tools on your `PATH`. The Diesel CLI also needs `libpq`, the PostgreSQL client library. Install both with `libpq`:

```bash
$ brew install libpq
$ echo 'export PATH="$(brew --prefix libpq)/bin:$PATH"' >> ~/.zshrc
```

Open a new terminal afterwards. That line is for zsh, the macOS default. In fish, run `fish_add_path (brew --prefix libpq)/bin` instead; in bash, add the same `export` line to `~/.bash_profile`.

WARNING: `libpq` is "keg-only" in Homebrew, which means it is installed but not linked into `/opt/homebrew/bin`. If `pg_dump` is "command not found", the `PATH` line above is missing.
{: .warning}

### Ubuntu

Ubuntu's default repositories ship an older PostgreSQL. To get version 18, add the official PostgreSQL repository first:

```bash
$ sudo apt install postgresql-common
$ sudo /usr/share/postgresql-common/pgdg/apt.postgresql.org.sh
$ sudo apt install postgresql-18 libpq-dev
```

The service starts on its own. Create a database superuser with your own user name, so that you can connect without `sudo`:

```bash
$ sudo -u postgres createuser --superuser $USER
```

`libpq-dev` gives you the client library the Diesel CLI links against. The client tools (`psql`, `pg_dump`, `pg_restore`) come with the server package.

### Checking PostgreSQL

On either system, this should print a single row:

```bash
$ psql -d postgres -c "select 1"
 ?column?
----------
        1
(1 row)
```

TIP: You don't need to create any databases by hand. Websnob creates its development and test databases, `<app>_dev` and `<app>_test`, the first time it needs them.
{: .tip}

## Installing dbmate

[dbmate](https://github.com/amacneil/dbmate) runs your database migrations. Websnob migrations are plain SQL files, so what you write is exactly what PostgreSQL runs.

On macOS:

```bash
$ brew install dbmate
```

On Ubuntu, download the binary from the latest release:

```bash
$ sudo curl -fsSL -o /usr/local/bin/dbmate \
    https://github.com/amacneil/dbmate/releases/latest/download/dbmate-linux-amd64
$ sudo chmod +x /usr/local/bin/dbmate
```

On an ARM machine, replace `amd64` with `arm64`.

## Installing the Diesel CLI

Websnob uses [Diesel](https://diesel.rs) to talk to the database. The Diesel CLI reads your database and writes `schema.rs`, which tells the Rust compiler what tables and columns exist. Install it with PostgreSQL support only:

```bash
$ cargo install diesel_cli --no-default-features --features postgres
```

This compiles from source and takes a minute or two.

WARNING: On macOS, if the build fails with `ld: library not found for -lpq`, Cargo can't find `libpq`. Point it there and try again: `PQ_LIB_DIR="$(brew --prefix libpq)/lib" cargo install diesel_cli --no-default-features --features postgres`.
{: .warning}

## Installing the Websnob CLI

The `websnob` command creates new applications and runs the everyday tasks around them: secrets, checking migrations, seeding and resetting the database, and deploying. Install it with Cargo:

```bash
$ cargo install websnob_cli
```

This installs a binary called `websnob`. Check that it runs:

```bash
$ websnob --help
```

You will see the list of commands, including `new`, `secrets`, `reset`, `seed` and `deploy`. Each one is covered in a later guide.

## Building for Your Servers

You only need this before your first deploy. Servers run Linux, and `websnob deploy` builds a statically linked binary for them, for `x86_64-unknown-linux-musl` unless the app's `websnob.toml` says otherwise. Add the target to Rust:

```bash
$ rustup target add x86_64-unknown-linux-musl
```

On Ubuntu, install the linker with `sudo apt install musl-tools`, and you're done. On macOS, install a cross-compiling linker:

```bash
$ brew install filosottile/musl-cross/musl-cross
```

and tell Cargo to use it, in `~/.cargo/config.toml`:

```toml
[target.x86_64-unknown-linux-musl]
linker = "x86_64-linux-musl-gcc"
```

Check that a release build works from your app's folder, once you have one:

```bash
$ cargo build --release --target x86_64-unknown-linux-musl
```

For ARM servers, use `aarch64-unknown-linux-musl` in each of these steps, and set it in the app's `websnob.toml`:

```toml
[build]
target = "aarch64-unknown-linux-musl"
```

## Verifying Your Setup

Run these commands. Each should print a version:

```bash
$ rustc --version
rustc 1.94.1 (e408947bf 2026-03-25)
$ psql --version
psql (PostgreSQL) 18.3
$ pg_dump --version
pg_dump (PostgreSQL) 18.3
$ dbmate --version
dbmate version 2.31.0
$ diesel --version
diesel
 Version: 2.3.7
 Supported Backends: postgres
$ websnob --version
websnob 0.3.0
```

Your version numbers may be newer.

If one of them fails, go back to that tool's section above.

You're ready to build your first application. Continue with [Getting Started with Websnob]({{ '/guides/getting-started.html' | relative_url }}).

## Keeping Up to Date

Update Rust with:

```bash
$ rustup update
```

Update the Websnob and Diesel CLIs by installing them again. Cargo replaces the old version:

```bash
$ cargo install websnob_cli
$ cargo install diesel_cli --no-default-features --features postgres
```

Update dbmate and PostgreSQL with your package manager, either `brew upgrade` or `sudo apt upgrade`.

The `websnob` CLI and the `websnob` library your application depends on are separate. To update the library in an application, run this in the application's folder, then run the tests:

```bash
$ cargo update -p websnob
$ cargo test
```

NOTE: Upgrading PostgreSQL to a new major version (for example from 17 to 18) doesn't move your existing data. In development the easiest fix is to start fresh: `websnob reset` drops the development database and rebuilds it from `schema.sql`, and `websnob seed` loads the seed data again.
{: .note}
