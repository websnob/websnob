---
layout: guide
title: Deploying
description: Ship a single binary to your own servers with one command.
---

<div class="intro" markdown="1">
After reading this guide, you will know:

* What a Websnob deployment looks like.
* What `websnob deploy` does, step by step.
* How staging and production work together.
* How to look at, and work on, a running app.
</div>

* TOC
{:toc}

## What Runs in Production

A Websnob app ships as one statically linked binary. On the server it runs in a Docker container, behind Caddy, which handles HTTPS. The database is a managed PostgreSQL server.

The servers and database are described with Terraform, in `blog/infrastructure/`, next to the Compose file and Caddyfile for each environment:

```
blog/infrastructure/
  terraform.tf
  compose.prod.yml
  Caddyfile.prod
```

`websnob new` creates these for Azure. Everything about a server is in the repository, so a new one can be built from scratch.

## Deploying

```
$ websnob deploy
```

That's the whole process. The command:

1. refuses to run if you have uncommitted changes, so what's deployed is always a commit,
2. checks that the secrets decrypt with the key it's about to upload,
3. builds the release binary for Linux (see [Building for Your Servers]({{ '/guides/installing.html' | relative_url }}#building-for-your-servers)),
4. creates or updates the servers with Terraform,
5. runs the database migrations,
6. uploads the secrets, key, Compose file and Caddyfile,
7. uploads the static files,
8. uploads the binary and restarts the app,
9. runs a short load test against the new version, if the app has one.

Migrations run before the new code starts, so the old code briefly runs against the new schema. Write migrations that the old code survives: add a column before the code that uses it, and drop it only after the code that used it is gone.

## Staging and Production

An app can have a staging server next to production. Turn it on in `blog/websnob.toml`:

```toml
[server]
staging = true
```

A new app's files describe production only, so staging needs its own copies of them:

* in `terraform.tf`, a copy of each `prod` resource named `staging`, with its own server and database, ending in `terraform_data.staging` and the outputs `staging_server_ip`, which `websnob` reads, and `staging_db_host`, the `DATABASE_HOST` for the secrets;
* `compose.staging.yml` and `Caddyfile.staging`, copies of the `prod` ones with `staging` in the service name, `WEBSNOB_ENV=staging`, and the staging domain;
* a `[staging]` section in the secrets, with its `DOMAIN` and `DATABASE_*` settings.

Then `deploy` goes to staging, and once you've checked it there:

```
$ websnob promote
```

`promote` doesn't build anything. It copies the binary, static files, migrations and secrets from staging to production, so production runs exactly what you tested on staging.

Without staging, `deploy` goes straight to production.

## What's Deployed

Every app answers `/version` with the commit it was built from:

```
$ curl https://blog.example/version
3f2a9c1e…
```

To see what the next deploy will ship, compare that commit with yours:

```
$ git log 3f2a9c1e..HEAD
```

Every app also answers `/health` with a 200 and a short text, without touching the database. Point your uptime monitor at it: when it fails, the app itself is down, not just slow.

```
$ curl https://blog.example/health
I'm still fast!
```

To go back to an earlier version, check out its commit and deploy it, then `promote` it if the app has staging. Migrations don't run backwards, so roll back a schema change with a new migration.

## Working on a Running App

| Command | Does |
|---|---|
| `websnob logs` | Shows the app's latest log lines, 50 unless `-n` says otherwise |
| `websnob restart` | Restarts the app |
| `websnob psql` | Opens `psql` on the app's database |
| `websnob dump` | Downloads a copy of a database |
| `websnob restore` | Loads a dump into a database |
| `websnob migrations` | Shows which migrations have run |
| `websnob run <binary>` | Runs one of the app's other binaries on the server, like a [job]({{ '/guides/scheduled-jobs.html' | relative_url }}) |

Each asks which environment you mean, or takes `--env prod`. See the [Command-Line Reference]({{ '/guides/cli.html' | relative_url }}) for every option.

## Setting Up Servers

Before the first deploy, Terraform needs an Azure subscription and a database password. Put them in `blog/infrastructure/terraform.tfvars`, which isn't committed:

```
azure_subscription_id = "…"
postgres_password = "…"
```

Then sign in with `az login`, run `terraform init` in `blog/infrastructure/`, and deploy. Terraform's state is kept in that folder; keep a backup of it, since it's what lets Terraform change the servers it created.
