---
layout: guide
title: Flash Messages and Redirects
description: Answer writes with a redirect and a flash message.
---

<div class="intro" markdown="1">
After reading this guide, you will know:

* Why a successful write answers with a redirect.
* How to show a message on the page after the redirect.
* When to answer with something other than a redirect.
</div>

* TOC
{:toc}

## Redirect After Every Write

When a create, update or delete succeeds, the handler doesn't render a page. It redirects to one:

```rust
use websnob::flash::redirect_with_flash;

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

The redirect is a `303 See Other`, which tells the browser to load the new page with a `GET`. Reloading that page then reloads the list of books, rather than submitting the form a second time.

## Flash Messages

A flash message is shown once, on the page after the redirect. `redirect_with_flash` adds a success message. For other kinds, add the message to the cookie jar and use `redirect`:

```rust
use websnob::flash::{redirect, FlashExt};

if !book.available {
    let jar = jar.flash_error("This book is checked out, so it can't be deleted.");
    return Ok(redirect(jar, "/books"));
}
```

| Method | `kind` |
|---|---|
| `flash_success` | `success` |
| `flash_error` | `error` |
| `flash_info` | `info` |

The handler must take the `CookieJar` and return it in the response, because that's where the message travels: in a cookie, to the next page. You can add several messages before redirecting.

## Showing Flash Messages

Every template gets the messages as `flash`. The layout shows them above the content:

```html
{% raw %}{% for msg in flash %}
  <div role="alert" class="alert alert-{{ msg.kind }}">{{ msg.message }}</div>
{% endfor %}{% endraw %}
```

Once a page has been shown, Websnob clears the messages, so they don't appear again on the page after.

## When Not to Redirect

* **Invalid input** answers with a 422 and the errors, not a redirect, so the form can show them next to its fields and keep what the user typed. See [Validations]({{ '/guides/validations.html' | relative_url }}).
* **A read**, like `index` or `show`, renders its page directly.

## Testing

Tests follow redirects, so after `click_button` the test is on the page the user ends up on, with the flash message in it:

```rust
app.login("user")
    .get("/books/new").await
    .fill_input("title", "Dune")
    .click_button("Create").await;

assert_eq!(app.status(), 200);
assert!(app.has_text("Book created."));
```
