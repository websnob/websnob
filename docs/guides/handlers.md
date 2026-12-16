---
layout: guide
title: Handlers
description: Write synchronous handlers, use extractors, and return errors.
---

<div class="intro" markdown="1">
After reading this guide, you will know:

* What a handler is, and why it's synchronous.
* Which extractors a handler can take.
* How to return pages, JSON, redirects and errors.
* How to keep handlers short, and how long they may run.
</div>

* TOC
{:toc}

## A Handler

A handler is a plain Rust function. Its arguments say what it needs from the request, and it returns a response:

```rust
pub fn show(
    Path(id): Path<i64>,
    auth: Auth<User>,
    templates: Templates,
    mut conn: DbConn,
) -> Result<impl IntoResponse, AppError> {
    let book = books::table.find(id).first::<Book>(&mut *conn)?;
    auth.permit(&book)?;
    Ok(templates.html("books/show.html", json!({ "book": book })))
}
```

Every handler behind the login checks a permission before it answers; see [Permissions]({{ '/guides/permissions.html' | relative_url }}). Each resource has one file, like `blog/src/handlers/books.rs`, with a function per action, named after the action.

## Synchronous on a Thread Pool

Handlers are not `async`. Diesel is synchronous, so an async handler would block its thread on every query anyway. Instead, Websnob runs each handler on a pool of threads made for blocking work, and the async server underneath stays free to accept other requests.

The handler runs in its request's context: errors are reported with the request they came from, and a test that has frozen the clock sees the frozen time inside the handler too.

## Extractors

Each argument is an extractor, which takes something from the request:

| Extractor | What it gives the handler |
|---|---|
| `Path(id): Path<i64>` | The `{id}` in the URL |
| `Query(params): Query<IndexParams>` | The query string, as a struct; see [Querying]({{ '/guides/querying.html' | relative_url }}) |
| `JsonOrForm(form): JsonOrForm<BookForm>` | The body, deserialized and validated; see [Forms]({{ '/guides/forms.html' | relative_url }}) |
| `mut conn: DbConn` | A database connection from the pool |
| `templates: Templates` | Renders templates |
| `jar: CookieJar` | The cookies, for flash messages |
| `session: Session` | The session: signing in and out, and values kept between requests |
| `auth: Auth<User>` | The signed-in user; see [Authentication]({{ '/guides/authentication.html' | relative_url }}) |

`JsonOrForm` reads the request body, so it must be the last argument. If an extractor fails, the handler doesn't run: a body that doesn't validate answers with a 422, and a request without a signed-in user is sent to sign in, or gets a 401 if it isn't a page load. See [Authentication]({{ '/guides/authentication.html' | relative_url }}).

## Responses

A handler returns anything that can become a response:

```rust
// A page
Ok(templates.html("books/index.html", json!({ "books": books })))

// JSON
Ok(Json(book))

// A redirect with a flash message
Ok(redirect_with_flash(jar, "/books", "Book created."))
```

## Errors

A handler returns `Result<_, AppError>`. Diesel errors convert into `AppError`, so `?` is enough for queries: a missing record becomes a 404, a mapped constraint a 422, and anything else a 500.

For other failures, return a `WebsnobError`:

| Error | Status |
|---|---|
| `WebsnobError::NotFound` | 404 |
| `WebsnobError::Unauthorized` | 401 |
| `WebsnobError::Forbidden(message)` | 403 |
| `WebsnobError::Conflict(message)` | 409 |
| `WebsnobError::one(message)`, `one_with_field(message, field)` | 422 |

```rust
if book.owner_id != auth.id {
    return Err(WebsnobError::Forbidden("This book belongs to someone else".into()).into());
}
```

A 500 shows the error, the SQL and a backtrace while you develop. In production it shows only "Internal error", and the details go to your monitoring service.

## Transactions

When a handler writes more than once, wrap the writes in a transaction, so a failure halfway leaves nothing behind:

```rust
let book = conn.transaction(|conn| {
    let book = form.into_new().create(conn)?;
    sync_book_tags(book.id, &tags, conn)?;
    Ok::<_, AppError>(book)
})?;
```

## Keep Handlers Short

A handler reads the request, calls what does the work, and answers. When it grows, move code out:

* A small piece used only by this file becomes a helper function. Prefix its name with `_`, like `_page_url`, so it's clear it isn't a route.
* Anything longer, or used by more than one handler, becomes a service: a function in `blog/src/services/`. See [Services]({{ '/guides/services.html' | relative_url }}).

## Time Limits

A request that takes longer than 30 seconds is answered with a 503 and the error page, and reported. A single query is cancelled after 20 seconds, so a slow query fails before its request does and frees its connection. And a request that waits more than 8 seconds for a free database connection fails, rather than queueing until it times out.

Work that takes longer, like a large export, doesn't belong in a request. Start it from the request and let the page poll for the result (see `data-poll` in [Frontend Without a Framework]({{ '/guides/frontend.html' | relative_url }})), or run it as a [scheduled job]({{ '/guides/scheduled-jobs.html' | relative_url }}). See [Exports and Downloads]({{ '/guides/exports.html' | relative_url }}).

## Testing Handlers

Test every handler through the routes that reach it, the way a user would. Cover the success and the errors: a missing record, a user without permission, invalid input. See [Testing Websnob Applications]({{ '/guides/testing.html' | relative_url }}).
