---
layout: guide
title: Forms
description: Build forms, send any HTTP method, and receive dates, checkboxes and nested fields.
---

<div class="intro" markdown="1">
After reading this guide, you will know:

* How a form is submitted, and what the handler receives.
* How to send `PUT` and `DELETE` from a form.
* How to receive dates, optional values, checkboxes and nested fields.
* How to fill in and submit forms in tests.
</div>

* TOC
{:toc}

## A Form

A form is plain HTML. Each input's `name` matches a field of the struct the handler receives:

```html
{% raw %}<form method="POST" action="/books">
  <label for="title">Title</label>
  <input type="text" id="title" name="title" required>
  <span class="hidden" id="title-error"></span>

  <label for="published_on">Published</label>
  <input type="date" id="published_on" name="published_on">
  <span class="hidden" id="published_on-error"></span>

  <button type="submit">Create</button>
</form>{% endraw %}
```

The `id` and the `-error` element let Websnob show validation errors next to the field; see [Validations]({{ '/guides/validations.html' | relative_url }}).

## How a Form Is Submitted

Websnob's JavaScript intercepts the submit and sends the form with `fetch`, form-encoded. Then:

* If the handler succeeds, it answers with a redirect. The browser follows it, and the new page replaces the old one.
* If the handler answers with a 422, the errors appear in the form, and what the user typed stays.

While a submission is in flight the form is disabled, so a double click can't submit it twice.

The handler receives the form through `JsonOrForm`. It accepts a form-encoded body or a JSON one, so the same handler serves your forms and any API client:

```rust
pub fn create(
    jar: CookieJar,
    auth: Auth<User>,
    mut conn: DbConn,
    JsonOrForm(form): JsonOrForm<BookForm>,
) -> Result<Response, AppError> {
    let new_book = form.into_new();
    auth.permit(&new_book)?;
    new_book.create(&mut *conn)?;
    Ok(redirect_with_flash(jar, "/books", "Book created."))
}
```

## PUT and DELETE

HTML forms can only send `GET` and `POST`. Add `data-method` for any other method:

```html
{% raw %}<form data-method="PUT" action="/books/{{ book.id }}">
  ...
  <button type="submit">Update</button>
</form>

<form data-method="DELETE" action="/books/{{ book.id }}">
  <button type="submit">Delete</button>
</form>{% endraw %}
```

A `DELETE` sends no body. A `GET` form, like a search box, sends its fields in the URL instead.

## Receiving Values

Form-encoded values all arrive as text, and Websnob turns them into your struct's types. A few kinds of input need help, from `websnob::deserialize`.

### Dates

A date input sends a calendar date, like `2026-12-11`, with no time and no time zone. Receive it as a `NaiveDate`; it needs no helper:

```rust
#[derive(Deserialize, garde::Validate)]
pub struct BookForm {
    #[garde(skip)]
    pub published_on: NaiveDate,
}
```

If you store the date as a `DATE` column, that's all. If you store a moment in time, a `TIMESTAMPTZ`, decide which moment the date means where you know the time zone, usually that of the record it belongs to, not the browser's:

```rust
use websnob::date_ext::{DateTimeExt, NaiveDateExt};

let tz = library.timezone();
let opens_at = form.opens_on.start_of_day_in(tz).with_timezone(&Utc);
let closes_at = form.closes_on.start_of_day_in(tz).end_of_day().with_timezone(&Utc);
```

Use these helpers rather than adding hours to midnight yourself: on days the clocks change, a day is 23 or 25 hours long, and in some time zones midnight doesn't exist.

A date input left empty sends `""`, which isn't a date, so an optional date needs the helper below.

### Optional Values

A select with an empty "None" option sends `""` when nothing is chosen. `empty_string_as_none` turns that into `None`:

```rust
#[serde(default, deserialize_with = "websnob::deserialize::empty_string_as_none")]
pub author_id: Option<i64>,
```

It works for any type that parses from text, like an optional `NaiveDate`. In an update form, where `None` means "leave the column alone", use `empty_or_null_as_none_nested` on an `Option<Option<T>>` instead: an empty value becomes `Some(None)`, which sets the column to `NULL`, so a user can clear what was there. See [Models and Diesel]({{ '/guides/models.html' | relative_url }}).

### Checkboxes

An unticked checkbox sends nothing at all. For a single yes-or-no checkbox, use `bool_from_checkbox` with `#[serde(default)]`, so a missing value is `false`:

```html
<input type="checkbox" name="available" value="true">
```

```rust
#[serde(default, deserialize_with = "websnob::deserialize::bool_from_checkbox")]
pub available: bool,
```

Because an unticked box sends nothing, an update form can't tell "unticked" from "not in the form". Give the checkbox's field a plain `bool` in the update form too, and always save it.

For a group of checkboxes with the same name, receive a `Vec<String>`; see [Associations]({{ '/guides/associations.html' | relative_url }}).

### Nested Fields

Brackets in a name build nested structures, so one form can hold a list of records:

```html
{% raw %}<input name="chapters[0][title]">
<input name="chapters[1][title]">
<input type="checkbox" name="chapters[0][tags][]" value="draft">{% endraw %}
```

```rust
pub chapters: Vec<ChapterForm>,
```

### JSON in a Field

When a page builds a value in JavaScript, like shapes drawn on a map, put it in a hidden input as JSON, and receive it with `json_or_seq`:

```html
<input type="hidden" name="shapes" data-type="json">
```

```rust
#[serde(default, deserialize_with = "websnob::deserialize::json_or_seq")]
pub shapes: Vec<Shape>,
```

### Which Button Was Clicked

A form with more than one submit button sends the `name` and `value` of the one that was clicked:

```html
<button type="submit">Save draft</button>
<button type="submit" name="publish" value="true">Publish</button>
```

```rust
#[serde(default)]
pub publish: Option<String>,
```

## Testing Forms

A test fills in a form the way a user would, by field name, and submits it by the button's text:

```rust
app.login("user")
    .get("/books/new").await
    .fill_input("title", "Dune")
    .fill_input("published_on", "1965-08-01")
    .select_option("author_id", &author.name)
    .check_checkbox("available")
    .click_button("Create").await;

assert_eq!(app.status(), 200);
assert!(app.has_text("Book created."));
```

`click_button` follows the redirect, so `status` and `has_text` describe the page the user ends up on. `select_option` picks an option by its visible text, as a user would. See [Pagesnob]({{ '/guides/pagesnob.html' | relative_url }}) for every method, and [Flaky Tests and Encodings]({{ '/guides/flaky-tests.html' | relative_url }}) for why tests send forms in two encodings.
