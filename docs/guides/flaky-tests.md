---
layout: guide
title: Flaky Tests and Encodings
description: Why a test can fail only some of the time, and how to make it fail every time.
---

<div class="intro" markdown="1">
After reading this guide, you will know:

* Why each test picks a request encoding at random.
* How to reproduce a failure that happens only on one encoding.
* The other common causes of tests that pass and fail at random.
</div>

* TOC
{:toc}

## Two Encodings, Picked at Random

A form can reach your handler in two encodings. Browsers running `websnob.js` send it form-encoded; API clients send JSON. `JsonOrForm` accepts both, but they go through different code: a form body is all strings, which are converted to numbers, dates and booleans, while a JSON body already has types.

So each test picks one of the two at random when it calls `TestApp::new()`. Over a few runs, every test covers both, without being written twice.

The two differ in ways that matter:

| | Form-encoded | JSON |
|---|---|---|
| An unchecked checkbox | Not sent at all | `false` |
| Ticked checkboxes that share a name | The name once for each, `tag_ids=3&tag_ids=7` | An array, `["3", "7"]` |
| A number field | `"3"`, converted by the server | `3` |
| An empty number field or select | `""` | `null` |
| An empty text or date field | `""` | `""` |

A field that's missing from the form body fails to deserialize unless the struct says what to use instead, which is why checkboxes in a form struct need `#[serde(default)]`. An empty date fails in both, unless the field uses `empty_string_as_none`; see [Forms]({{ '/guides/forms.html' | relative_url }}).

A checkbox counts as one of a group, and is sent in an array, when its `value` is something other than `true`, `on` or `1`, like a tag's id, even if it's the only one on the page.

## Reproducing an Encoding Failure

A test that fails on only one encoding fails in about half of all runs. To make it fail every time, pin the encoding with `PAGESNOB_ENCODING`:

```
$ PAGESNOB_ENCODING=form cargo test books::test_create
$ PAGESNOB_ENCODING=json cargo test books::test_create
```

One of the two fails every time. Fix it, then run both again.

When you change how forms are deserialized, run the whole suite with each encoding before you commit:

```
$ PAGESNOB_ENCODING=form cargo test && PAGESNOB_ENCODING=json cargo test
```

## Other Causes

When a test still fails at random with the encoding pinned, it's usually one of these.

**Order without `ORDER BY`.** PostgreSQL returns rows in whatever order is cheapest, and that changes. A test that expects the first book on the page to be the first one it created passes until it doesn't. Sort every list a user sees, and sort what the test compares.

**The real time.** A test that runs near midnight, or at the end of a month, sees a different day than it expects. Freeze the clock; see [Testing Time]({{ '/guides/testing-time.html' | relative_url }}).

**Shared rows.** A test's records are invisible to the others, and rolled back when it ends. But data seeded once for every connection, rather than once per connection, is shared: a test that updates such a row locks it until the test ends, and other tests that touch it wait. Create what you change, rather than changing what's seeded.

**Random values that can repeat.** `rand::random::<u64>()` won't repeat; a random number from 1 to 100 gives two records the same value about once in a hundred runs. Make random unique values wide.

**Randomness in the code under test.** When code picks something at random, pass the choice in, so the test can decide it.

## Don't Retry

Don't rerun a failing test until it passes, or mark it to be retried in CI. A test that fails at random is pointing at a real difference: between encodings, between days, or between orders. Make it fail every time, then fix it.
