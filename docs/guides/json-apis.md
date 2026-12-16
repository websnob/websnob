---
layout: guide
title: JSON APIs
description: Serve API clients with the same handlers, models and tests as your pages.
---

<div class="intro" markdown="1">
After reading this guide, you will know:

* How to add API routes, and authenticate their clients.
* How an API handler reads JSON and answers with it.
* What an error looks like to an API client.
* How to accept large uploads without overloading the server.
* How to test an API.
</div>

* TOC
{:toc}

## API Routes

Put the API in its own router, nested under `/api`, with the `authenticate_bearer` layer instead of the session one:

```rust
let api = Router::new()
    .resources("/books", |r| r.create(api::books::create))
    .layer(middleware::from_fn(report_validation_errors))
    .layer(middleware::from_fn(ensure_permissions_checked))
    .layer(middleware::from_fn_with_state(state.clone(), authenticate_bearer::<ApiClient>));

Router::new().nest("/api", api)
```

Clients send their token in an `Authorization: Bearer …` header; see [Authentication]({{ '/guides/authentication.html' | relative_url }}). `report_validation_errors` reports every 422 as a warning to your monitoring, so a client sending you broken data shows up on your side, not only in its own logs. `ensure_permissions_checked` works as it does for pages: an API handler that checks no permission answers with a 403. See [Permissions]({{ '/guides/permissions.html' | relative_url }}).

API handlers live in `handlers/api/`, one file per resource, like any other handler. When versioning matters, put the version in the path, `/api/v1`, and give each version its own folder.

## Reading and Answering JSON

`JsonOrForm` reads a JSON body as readily as a form, and validates it the same way. Answer with `Json`:

```rust
use axum::Json;
use serde_json::json;

pub fn create(
    auth: Auth<ApiClient>,
    mut conn: DbConn,
    JsonOrForm(input): JsonOrForm<BookInput>,
) -> Result<impl IntoResponse, AppError> {
    let new_book = input.into_new(auth.id);
    auth.permit(&new_book)?;
    let book = services::create_book(&mut conn, new_book)?;
    Ok(Json(json!({ "status": "success", "data": { "id": book.id } })))
}
```

`authenticate_bearer` finds the client's account, so the handler gets it with `Auth<ApiClient>`, as a page gets the signed-in user with `Auth<User>`. A user can be an API client too, with a `BearerAuthable` impl that finds the user by an API token of theirs.

When the same thing can be created from a page and from the API, put the work in a service, and call it from both handlers. The handlers then differ only in how they answer: a redirect for the page, JSON for the API.

## Errors

Errors reach an API client as JSON, with the same shape everywhere:

```json
{ "errors": [{ "message": "Title has already been taken", "field": "title" }] }
```

| Status | When |
|---|---|
| 401 | No token, or an unknown one |
| 403 | `WebsnobError::Forbidden`: the client may not do this |
| 404 | No such record |
| 409 | `WebsnobError::Conflict`: it clashes with what exists, like a record sent twice |
| 422 | Invalid input, from the form's rules or a database constraint |
| 500 | Anything else. Only "Internal error" in release builds; the details go to your logs |

JSON responses don't get the [error page]({{ '/guides/error-pages.html' | relative_url }}). A 401, a 404, a 503 timeout or a panic has no body of its own; a client that sends `Accept: application/json` gets it in the same shape, `{ "errors": [{ "message": "Not Found" }] }`, and one that doesn't gets the HTML page. Clients should go by the status either way.

Return a `Conflict` when a client resends something it already sent, such as a record with the same unique id. Clients retry after a timeout, and a 409 tells them the first attempt got through. A broken unique constraint is a 422 on its own, like any other constraint, so check for the earlier record first, and answer with the 409 yourself:

```rust
if books::table.filter(books::external_id.eq(&input.external_id)).count().get_result::<i64>(&mut *conn)? > 0 {
    return Err(WebsnobError::Conflict("This book was already created".into()).into());
}
```

If a client already expects another error shape, add a layer that rewrites failures on its routes, rather than changing each handler.

## Large Uploads

Axum refuses bodies over 2MB. Raise the limit only on the routes that need it:

```rust
use axum::extract::DefaultBodyLimit;

Router::new()
    .resources("/imports", |r| r.create(api::imports::create))
    .layer(DefaultBodyLimit::max(16 * 1024 * 1024))
```

The body limit only bounds what's read into memory. What bounds the work is a limit on what's in the body: cap the number of rows an upload may have, and answer with a 422 that tells the client to split the file when it has more. A request must finish within 30 seconds, and its queries within 20.

For data that arrives in volume, like millions of records a year:

* **Let clients send many records in one request.** One request per record spends most of its time on HTTP and on the transaction, not on the insert.
* **Insert in batches.** `diesel::insert_into(table).values(&rows)` inserts a `Vec` in one statement.
* **Report per record.** When one record of many is invalid, save the rest, and answer with which records failed and why.
* **Do slow follow-up work later.** Recalculating totals from a request makes it slow; mark what changed, and let a [scheduled job]({{ '/guides/scheduled-jobs.html' | relative_url }}) catch up.

See [Performance]({{ '/guides/performance.html' | relative_url }}).

## Same-Origin Writes

Websnob refuses a write that a browser sends from another site. API clients that aren't browsers send no `Origin` header, so their writes pass. A browser page on another site can't call your API's writes, unless you add a route outside the default middleware for it.

## Testing

Set the token with `set_header`, and send a JSON body with `post`:

```rust
#[tokio::test]
async fn test_create_book() {
    let mut app = TestApp::new().await;
    app.set_header("authorization", format!("Bearer test-api-key-{}", app.index));

    app.post("/api/books", json!({ "title": "Dune" }).to_string().into()).await;

    assert_eq!(app.status(), 200);
    assert_eq!(app.json()["status"], "success");
}
```

Give the test seed an API client with a token for each connection, like it has a user. Then test every error a client can get: no token, invalid input, a duplicate, and a record that isn't theirs.

```rust
#[tokio::test]
async fn test_create_book_twice() {
    let mut app = TestApp::new().await;
    app.set_header("authorization", format!("Bearer test-api-key-{}", app.index));
    let body = json!({ "external_id": "dune-1", "title": "Dune" }).to_string();

    app.post("/api/books", body.clone().into()).await;
    app.post("/api/books", body.into()).await;

    assert_eq!(app.status(), 409);
}
```
