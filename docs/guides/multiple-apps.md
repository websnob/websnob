---
layout: guide
title: Multiple Apps in One Workspace
description: Keep several Websnob apps in one repository, each with its own settings and servers.
---

<div class="intro" markdown="1">
After reading this guide, you will know:

* How a workspace with several apps is laid out.
* How to tell the `websnob` command which app you mean.
* What each app must keep to itself.
</div>

* TOC
{:toc}

## One Workspace, Several Apps

A Cargo workspace can hold several Websnob apps, next to each other:

```
Cargo.toml
blog/
blog_models/
blog_load_tests/
shop/
shop_models/
```

Each app is a crate with its own models crate, and everything it needs in its own folder: views, static files, translations, migrations, secrets and infrastructure. Apps share nothing but the code you choose to put in a shared crate.

Add a new app to the workspace with `websnob new` from the workspace folder, or by listing its crates in the workspace's `members`. From a folder further down, `websnob new` asks first whether to add the app to the workspace or to make a workspace of its own, and from a script it refuses.

## Choosing the App

Every `websnob` command acts on one app. Name it with `--project`:

```
$ websnob --project shop deploy
$ websnob --project shop secrets edit
```

Or set `WEBSNOB_PROJECT=shop` in your shell, to work on one app for a while.

Without either, the command uses the workspace's `default-members`, the same setting that decides what `cargo run` starts:

```toml
[workspace]
members = ["blog", "blog_models", "shop", "shop_models"]
default-members = ["blog"]
```

`cargo test` runs the default app's tests; `cargo test -p shop` runs another's.

## What Each App Keeps to Itself

**Its own key.** Give each app its own `MASTER_KEY`, in its own folder. A deploy uploads the key to the app's servers, so with a shared key, a breach of one app's server would expose every app's secrets. An app without a key of its own uses one from a parent folder.

**Its own databases.** Each app has its own development, test and production databases. Two apps that share a test database rebuild it from different schemas, and their test runs break each other.

**Its own servers.** Each app's `infrastructure/` folder describes its own servers, and Terraform keeps its state there. When you start a new app by copying an existing one, don't copy `terraform.tfstate` or `terraform.tfvars`: with the old app's state, Terraform would manage, and could destroy, the old app's servers.

**Its own settings.** An app's `websnob.toml` says how to reach its servers and whether it has staging:

```toml
[server]
user = "deploy"
ssh_key = "~/.ssh/id_ed25519"
staging = true

[build]
target = "x86_64-unknown-linux-musl"
```

Every key is optional. `build.target` is the platform of the binary `deploy` builds; see [Installing Websnob]({{ '/guides/installing.html' | relative_url }}#building-for-your-servers).
