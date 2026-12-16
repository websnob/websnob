---
layout: guide
title: Contributing to Websnob
description: How the framework is organised, how to test a change, and the rules a change follows.
---

<div class="intro" markdown="1">
After reading this guide, you will know:

* How the Websnob repository is organised.
* How to run the framework's tests.
* The conventions a change to Websnob follows.
* How to preview these guides.
</div>

* TOC
{:toc}

## Reporting a Problem

Report bugs and suggest changes on [GitHub]({{ site.github_url }}). A bug report is most useful with the smallest test that fails: a `TestApp` test is usually a few lines, and a failing test is a bug report and a fix's first step at once.

## The Repository

| Crate | What it is |
|---|---|
| `websnob` | The framework: database, routing, middleware, templates, testing |
| `pagesnob` | The simulated browser used by tests |
| `websnob_cli` | The `websnob` command, and the secrets library |
| `websnob_build` | Dependency-free helpers for an app's `build.rs`, like `websnob_build::git_hash()` |
| `demo`, `demo_models` | The template app that `websnob new` copies, renaming `demo` to the new app's name |

The framework crates are open source, so keep them free of any app's names and vocabulary: use `myapp`, users and items in examples. The demo has no other word containing "demo", or the renaming would change it too.

Apps in the same workspace use the framework through a path dependency, so a change to Websnob is tried in a real app straight away.

## Testing a Change

The demo's settings aren't committed, so a fresh checkout creates them once:

```
$ cargo run -q -p websnob_cli -- --project demo secrets init
```

Then run the framework's own tests, then the apps' tests:

```
$ cargo test -p websnob -p pagesnob -p websnob_cli
$ cargo test --workspace
```

The `websnob_cli` tests include one that runs `websnob new` and then the new app's tests, so a change to the demo, or to Websnob's API, that would break a new app fails there. Its first run takes a few minutes.

When you change how forms are read, run the suite with both encodings; see [Flaky Tests and Encodings]({{ '/guides/flaky-tests.html' | relative_url }}).

Every change comes with tests. A fix comes with a test that fails without it.

## Conventions

**websnob.js and Pagesnob move together.** Pagesnob exists to send the same requests as `websnob.js`, so tests see what users see. A change to how one submits forms or follows links is made in the other in the same commit.

**Make the safe path the only path.** A protection is on by default, with no setting to turn it off. Prefer an error at startup or in a test to one in production.

**Every failure is reported.** Don't swallow an error with `.ok()` or `unwrap_or_default()`. Return it, so it reaches the user as an error and monitoring as a report.

**Time comes from the clock.** Use `websnob::clock::now()`, never `Utc::now()`, and the helpers in `date_ext` for day boundaries.

**Comments are one line.** Say why, not what. If it takes a paragraph, the code probably wants to be simpler.

**Helpers are short.** A function in a handler file that isn't a route starts with `_`. When it grows, it moves to a service.

**Schemas use modern SQL.** Primary keys are `BIGINT GENERATED ALWAYS AS IDENTITY`, and timestamps are `TIMESTAMPTZ`.

## These Guides

The guides are Markdown, in `docs/guides/`, built by GitHub Pages. To preview them:

```
$ cd docs
$ bundle install
$ bundle exec jekyll serve --livereload
```

Then open <http://localhost:4000/websnob/>. The sidebar and the guides index both come from `docs/_data/guides.yml`.

Write the way the existing guides do: short sentences, a working example for each idea, and nothing the code doesn't do.

## License

Websnob is licensed under either the MIT license or the Apache License 2.0, at your option. Unless you say otherwise, anything you contribute is licensed the same way.
