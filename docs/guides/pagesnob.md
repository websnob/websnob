---
layout: guide
title: Pagesnob
description: The simulated browser your tests use to read pages, fill in forms and click.
---

<div class="intro" markdown="1">
After reading this guide, you will know:

* What Pagesnob is, and what it doesn't do.
* How to find text, links, buttons and fields on a page.
* How to fill in and submit forms, including fields added by JavaScript.
* Why Pagesnob refuses to guess.
</div>

* TOC
{:toc}

## A Browser Without a Browser

Pagesnob is the browser in Websnob's tests. It parses the HTML a handler returns, and lets the test read it, fill in its forms and click its links and buttons. Each click becomes the request a real browser running `websnob.js` would send.

It doesn't render, apply CSS or run JavaScript, which is why it's fast. `websnob.js` and Pagesnob are kept in step, so the requests match: forms use `data-method`, `GET` forms put their fields in the query string, and the button that was clicked is submitted with the form.

You use Pagesnob through `TestApp`, which also sends the requests, keeps cookies and follows redirects. See [Testing Websnob Applications]({{ '/guides/testing.html' | relative_url }}).

## Reading a Page

```rust
app.get("/books").await;

assert!(app.has_text("Dune"));
assert!(app.has_link("New book"));
assert!(app.has_button("Delete"));
assert!(app.has_input("search"));
assert_eq!(app.input_value("search"), Some("du"));
```

| Method | Matches |
|---|---|
| `has_text(text)` | Text anywhere on the page |
| `has_link(text)` | A link whose text is exactly `text` |
| `has_button(text)` | A button whose text is exactly `text` |
| `has_input(name)` | A form field with that `name` |
| `input_value(name)`, `input_value_with_id(id)` | The value of a field |
| `text()` | The whole body, as a string |
| `json()` | The body, parsed as JSON |

Pagesnob escapes the text you pass, the way the template did, so `has_text("Tom & Jerry")` finds a page that says `Tom &amp; Jerry` in its HTML.

## Filling In a Form

Find fields by their `name`, the key the handler receives:

```rust
app.get("/books/new").await
    .fill_input("title", "Dune")
    .select_option("genre", "Science fiction")
    .check_checkbox("published")
    .click_button("Create").await;
```

| Method | Does |
|---|---|
| `fill_input(name, value)` | Types into a text, number, date or hidden field, or a textarea |
| `fill_input_with_id(id, value)` | The same, for a field found by its `id` |
| `select_option(name, text)` | Chooses the option with that visible text |
| `check_checkbox(name)`, `uncheck_checkbox(name)` | Ticks or clears a checkbox |
| `check_checkbox_value(name, value)`, `uncheck_checkbox_value(name, value)` | Ticks or clears one of several checkboxes that share a name |
| `attach_file(name, contents)` | Chooses a file for a `data-file-text` input |

Disabled fields aren't submitted, as in a browser. Filling one in enables it, the way a script on the page would before the user types.

## Clicking

```rust
app.click_link("Edit").await;
app.click_button("Delete").await;
app.click_button_with_id("save-draft").await;
```

`click_link` follows the link with exactly that text. `click_button` submits the form the button belongs to, either by being inside it or through its `form` attribute, with the fields as they are now. Use `click_button_with_id` when two buttons share a text.

## Fields Added by JavaScript

Pagesnob doesn't run your scripts. When a script adds fields to a form, like an "Add another author" button, add them in the test the same way:

```rust
app.get("/books/new").await
    .fill_input("title", "Good Omens")
    .add_input("book-form", "authors[0][name]", "Terry Pratchett")
    .add_input("book-form", "authors[1][name]", "Neil Gaiman")
    .click_button("Create").await;
```

`add_input` takes the form's `id`. There are also `add_number_input`, `add_time_input` and `add_checkbox`, and `remove_input` takes a field away.

## No Guessing

When a test asks for something that isn't there, or is there twice, Pagesnob panics instead of picking one:

```
no input with name "titel"
found multiple buttons with inner_text "Delete"
no link with inner_text "Delete". Hint: Use `click_button` instead.
```

A guess would let a test pass against the wrong form, or the wrong row. A panic points at the line to fix. Where it can, the message says what you probably meant.

## Every Link Is Checked

After each page loads, every link and form action on it that starts with `/` is checked against the router. If one leads nowhere, the test fails with "No route for", even if the test never clicks it. A template with a mistyped URL can't pass a test that renders it.

## Pagesnob on Its Own

Pagesnob is a separate crate with no dependency on the rest of Websnob. Its command-line tool prints what it finds in a page, which helps when a test can't find a field:

```
$ cargo install pagesnob
$ pagesnob page.html
```
