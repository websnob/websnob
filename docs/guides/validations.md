---
layout: guide
title: Validations
description: Validate in the database first, add garde rules where they help, and return 422s.
---

<div class="intro" markdown="1">
After reading this guide, you will know:

* Why Websnob validates in the database first.
* How to turn database constraints into errors on form fields.
* When to add `garde` rules, and how.
* How to report a validation error from a handler.
* How errors reach the form, and how to test them.
</div>

* TOC
{:toc}

## Database First

Websnob supports validation both at the application level and at the database level. Database validations should be added whenever possible. Application-level validations can cover complex cases, and can give nicer error messages on top of database validations for simple cases.

Both end the same way: a **422** response listing what's wrong, which Websnob's JavaScript shows next to the right fields.

## Database Constraints

Write rules into the table, with `NOT NULL`, `UNIQUE` and `CHECK`, and name every constraint:

```sql
CREATE TABLE books (
  id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  title TEXT NOT NULL,
  pages INTEGER NOT NULL,
  borrowed_at TIMESTAMPTZ,
  returned_at TIMESTAMPTZ,
  CONSTRAINT books_title_unique UNIQUE (title),
  CONSTRAINT books_title_length CHECK (length(title) BETWEEN 1 AND 200),
  CONSTRAINT books_pages_positive CHECK (pages > 0),
  CONSTRAINT books_returned_after_borrowed CHECK (returned_at >= borrowed_at)
);
```

Map each constraint's name to a message, and optionally to a form field, in `blog/src/app_error.rs`:

```rust
impl ConstraintList for Constraints {
    const CONSTRAINTS: &'static [ConstraintMapping] = &[
        ("books_title_unique", "Title has already been taken", Some("title")),
        ("books_title_length", "Title must be between 1 and 200 characters", Some("title")),
        ("books_pages_positive", "Pages must be greater than 0", Some("pages")),
        ("books_returned_after_borrowed", "`Returned` must be after `Borrowed`", None),
    ];
}
```

When a query breaks a mapped constraint, `?` turns it into a 422 with that message. An error with a field shows next to that field; one without shows at the top of the form. A constraint you haven't mapped becomes a 500, and is reported to your monitoring service.

The handler doesn't need to do anything beyond its `?`:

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

## Adding garde Rules

The database stops at the first broken constraint, so a form with three mistakes shows only one. And some rules can't be written as a constraint, or would be awkward to. That's when to add a `garde` rule.

Derive `garde::Validate` on the form structs, which hold what the user sent (see [Models and Diesel]({{ '/guides/models.html' | relative_url }})). Give every field a rule or `#[garde(skip)]`, so a missing rule is a choice rather than an oversight:

```rust
#[derive(Deserialize, garde::Validate)]
pub struct BookForm {
    #[garde(length(min = 1, max = 200), custom(capitalized))]
    pub title: String,
    #[garde(skip)]
    pub pages: i32,
}
```

Here `length` repeats the database check so it's reported together with any other mistakes, and `capitalized` is a rule the table doesn't have. The [garde documentation](https://docs.rs/garde) lists every rule.

A custom rule is a function that takes the value and returns `garde::Result`:

```rust
fn capitalized(value: &str, _ctx: &()) -> garde::Result {
    if value.starts_with(char::is_uppercase) {
        Ok(())
    } else {
        Err(garde::Error::new("must start with a capital letter"))
    }
}
```

For an `UpdateBookForm`, where every field is an `Option`, wrap the rules in `inner(...)`. They then apply only when the field is present:

```rust
#[garde(inner(length(min = 1, max = 200), custom(capitalized)))]
pub title: Option<String>,
```

You don't call `validate()` yourself. The `JsonOrForm` extractor parses the request, then validates it, and answers with a 422 if either fails, before your handler runs.

## Validating in a Handler

Some checks need data from the database, or the current user. Return a `WebsnobError` from the handler, and it becomes a 422 like any other:

```rust
use websnob::error::WebsnobError;

if book.is_checked_out() {
    return Err(WebsnobError::one_with_field("This book is checked out", "status").into());
}
```

`WebsnobError::one("...")` does the same without a field.

## The Error Response

Every validation error, from any layer, has the same shape:

```json
{
  "errors": [
    { "message": "length is greater than 200", "field": "title" },
    { "message": "`Returned` must be after `Borrowed`" }
  ]
}
```

On API routes behind the `report_validation_errors` layer, 422s are also reported to your monitoring service, so a client that keeps sending bad data shows up there, not only in that client's error messages.

## Showing Errors in Forms

Websnob's JavaScript submits the form. When the answer is a 422, it shows each error in the element whose id is the field name followed by `-error`, and adds the `input-error` class to the element whose id is the field name, so give each input an `id` equal to its `name`:

```html
<input type="text" id="title" name="title" class="input input-bordered w-full" required maxlength="200">
<span class="label text-error text-xs hidden" id="title-error"></span>
```

Errors without a field go in the `#errors` alert in your layout, which `websnob new` creates for you. The page is not reloaded, so whatever the user typed stays in the form.

TIP: HTML attributes like `required` and `maxlength` give instant feedback before anything is sent. Keep them, but don't rely on them: only the server's checks count.
{: .tip}

## Testing Validations

Fill in the form with one bad value, submit it, and check the 422 and its message:

```rust
#[tokio::test]
async fn test_create_with_duplicate_title() {
    let mut app = TestApp::new().await;
    let existing = create_book(&mut app);

    app.login("user")
        .get("/books/new").await
        .fill_input("title", &existing.title)
        .click_button("Create").await;

    assert_eq!(app.status(), 422);
    assert_eq!(app.json()["errors"][0]["message"], "Title has already been taken");
}
```

`create_book` is the helper from [Getting Started]({{ '/guides/getting-started.html' | relative_url }}), which gives every book a random title: tests that insert the same title at the same time would wait on each other's unique index.

Test each rule through both the new and the edit form, since `BookForm` and `UpdateBookForm` carry their own copies of the rules. The items' tests in `blog/src/handlers/items.rs` share one helper, `create_and_update_failure`, that does both.
