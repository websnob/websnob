---
layout: guide
title: Error Pages
description: Show your own page for a 404, a 500 and other errors, and test it.
---

<div class="intro" markdown="1">
After reading this guide, you will know:

* Which errors get the error page, and which answer with JSON.
* How to change the error page.
* How to test it.
</div>

* TOC
{:toc}

## One Template for Every Error

Every app has a `views/error.html`. Websnob renders it for any 4xx or 5xx response that isn't JSON: an unknown path, a missing record, a form sent by a signed-out visitor, a timeout or a panic. A signed-out visitor who loads a page is sent to the sign-in page instead. It gets two variables:

```html
{% raw %}<!DOCTYPE html>
<html>
  <head>
    <title>{{ status_code }} - Blog</title>
  </head>
  <body>
    <h1>{{ status_code }}</h1>
    <p>{{ message }}</p>
    <a href="/">Go Home</a>
  </body>
</html>{% endraw %}
```

`message` is the status's standard reason, like "Not Found". The template is compiled into the binary, as the `error_page` of the app's `APP` in `lib.rs`, and the router passes it to `default_middleware`:

```rust
default_middleware(router, domain, APP.error_page)
```

Keep it standalone: it doesn't extend `base.html`, and it doesn't use variables from the request, so it still renders when the error happened before the request got that far.

## Unknown Paths

The router's fallback answers any path without a route with a 404, which then gets the error page:

```rust
pub async fn not_found() -> StatusCode {
    StatusCode::NOT_FOUND
}
```

```rust
.fallback(not_found::not_found)
```

A handler that looks up a record by id gets the same 404 when there's no such record: Diesel's `NotFound` error becomes one. Test that once per resource:

```rust
app.login("user").get("/books/0/edit").await;
assert_eq!(app.status(), 404);
```

## Errors That Stay JSON

A response whose `Content-Type` is `application/json` is left alone. A request that asks for JSON, with `Accept: application/json`, never gets the page either: an error without a body gets `{ "errors": [{ "message": "Not Found" }] }` instead. That covers:

* **Validation errors**, a 422 with the field errors, which `websnob.js` shows in the form. See [Validations]({{ '/guides/validations.html' | relative_url }}).
* **Conflicts and forbidden actions** returned as `WebsnobError::Conflict` or `Forbidden`, with their message.
* **Internal errors** returned through `AppError`. In development the body has the error, a hint and a backtrace; in release builds only "Internal error".
* **Everything an API returns**. See [JSON APIs]({{ '/guides/json-apis.html' | relative_url }}).

## Testing

Test the 404 page once:

```rust
#[tokio::test]
async fn test_not_found() {
    let mut app = TestApp::new().await;
    app.get("/nonexistent-page").await;
    assert_eq!(app.status(), 404);
    assert!(app.has_text("Not Found"));
}
```
