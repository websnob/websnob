---
layout: guide
title: Websnob Compared
description: How Websnob differs from Laravel for Rust, Loco and Rwf.
---

<div class="intro" markdown="1">
After reading this guide, you will know:

* How Websnob compares with the other full-stack Rust web frameworks.
* When one of them is a better fit than Websnob.
</div>

* TOC
{:toc}

## The Frameworks

* [Laravel for Rust](https://laravel.com/rust/docs/) brings Laravel to Rust, on Axum and Tokio. It's in beta.
* [Loco](https://loco.rs) calls itself "the one-person framework for Rust" and follows Rails closely. It's past version 1.0.
* [Rwf](https://github.com/levkk/rwf) is a comprehensive MVC framework with its own HTTP server and ORM. It's in beta.

All four are full-stack: routing, a database layer, migrations, templates and a CLI. They differ in what they optimize for.

NOTE: This comparison was written in December 2026, from each framework's own documentation. These projects move fast, so check their docs for anything that matters to your decision.
{: .note}

## At a Glance

| | Websnob | Laravel for Rust | Loco | Rwf |
|---|---|---|---|---|
| **Handlers** | Sync | Async | Async | Async |
| **Built on** | Axum | Axum | Axum | Its own server |
| **Database layer** | Diesel | Its own query builder and models | SeaORM | Its own ORM |
| **Databases** | PostgreSQL | PostgreSQL, MySQL, MariaDB, SQLite | PostgreSQL, SQLite | PostgreSQL |
| **Migrations** | SQL | Rust, forward-only | Rust | SQL, up and down |
| **Frontend** | Server-rendered, minimal JS | Inertia and React by default | Server-rendered or an SPA | Server-rendered with Turbo |
| **Needs Node.js** | No | Yes, by default | Only for an SPA | Not documented |
| **Default auth** | Encrypted cookie sessions, revocable | Cookie sessions | JWT | Encrypted cookie sessions |
| **Test isolation** | Rolled-back transaction per test | Rolled-back transaction per test | A fresh database, or serial tests | Not documented |
| **Background work** | Scheduled functions | Queues and a scheduler | Workers and a scheduler | Job queue and cron |
| **Deploying** | `websnob deploy` to your servers | Laravel Cloud recommended | Docker, nginx or Lambda generators | `rwf-cli package` |

## Where Websnob Differs

**Sync handlers.** The other three are async throughout. Websnob runs plain blocking functions on a thread pool, because Diesel is synchronous and the database limits throughput first.

**Tests as the main feature.** Laravel for Rust isolates tests much like Websnob does, with a transaction per test against a real database. Websnob is built around making that fast, and its test browser fills in forms, clicks buttons and checks that every link leads to a real route.

**Revocable sessions.** Loco defaults to JWTs, and Rwf keeps the whole session in an encrypted cookie. Neither can be revoked on the server before it expires. Websnob keeps its session in an encrypted cookie too, but checks it against the account's `session_epoch`, which signing out moves on, ending every copy of the cookie.

**No JavaScript toolchain.** Laravel for Rust builds its default frontend with React and Vite. Websnob renders on the server, and its JavaScript and CSS libraries are static files, with nothing to build.

**Fewer batteries.** Laravel for Rust ships mail, queues, WebSockets, notifications, caching and more. Loco ships mailers, workers, storage and caching. Websnob has file storage but none of the rest yet, and prefers a scheduled function to a job queue.

**PostgreSQL only.** Like Rwf, Websnob supports only PostgreSQL. Laravel for Rust and Loco also support SQLite, and Laravel for Rust supports MySQL.

## Choosing

Choose **Laravel for Rust** if you know Laravel, want a React frontend, or need its batteries: mail, queues, WebSockets and the rest.

Choose **Loco** if you know Rails, are building a JSON API with token auth, or want generators that scaffold a resource for you.

Choose **Rwf** if you want Turbo-style pages, WebSockets, or a way to move a Django or Rails app to Rust a piece at a time.

Choose **Websnob** if you are building a CRUD business application on PostgreSQL, and want a test suite fast enough to run on every change.
