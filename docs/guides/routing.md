---
layout: guide
title: Routing and Resources
description: Map URLs to handlers with resources and the seven standard actions.
---

<div class="intro" markdown="1">
After reading this guide, you will know:

* How a resource maps URLs to handlers.
* When to use a singular resource.
* How to group routes behind a login, and nest them under a path.
* What to do with an action that isn't one of the seven.
</div>

* TOC
{:toc}

## Resources

Routes live in `blog/src/router.rs`. Most are declared as resources:

```rust
use websnob::resources::ResourceExt;

Router::new().resources("/books", |r| {
    r.index(books::index)
     .new(books::new)
     .create(books::create)
     .show(books::show)
     .edit(books::edit)
     .update(books::update)
     .destroy(books::destroy)
})
```

Each action has a fixed method and path:

| Action | Method | Path | What it does |
|---|---|---|---|
| `index` | `GET` | `/books` | Lists books |
| `new` | `GET` | `/books/new` | Shows the form for a new book |
| `create` | `POST` | `/books` | Creates a book |
| `show` | `GET` | `/books/{id}` | Shows one book |
| `edit` | `GET` | `/books/{id}/edit` | Shows the form for editing a book |
| `update` | `PUT` | `/books/{id}` | Updates a book |
| `destroy` | `DELETE` | `/books/{id}` | Deletes a book |

List only the actions you need. A resource with nothing but a list is a resource too:

```rust
.resources("/reports", |r| r.index(reports::index))
```

A handler reads the `{id}` from the path with the `Path` extractor:

```rust
pub fn show(Path(id): Path<i64>, templates: Templates, mut conn: DbConn) -> Result<impl IntoResponse, AppError> {
    ...
}
```

Handlers are plain synchronous functions. The resource runs each one on a thread pool for you; see [Handlers]({{ '/guides/handlers.html' | relative_url }}).

## Singular Resources

Some things exist once per user: their session, their profile, their settings. There's no list and no id to choose, so use `resource`:

```rust
.resource("/session", |r| {
    r.new(session::new)
     .create(session::create)
     .destroy(session::destroy)
})
```

The paths drop the `{id}`: `GET /session/new` shows the login form, `POST /session` logs in and `DELETE /session` logs out. Which session is meant comes from the request, not the URL.

## Grouping Routes

Build a router for each group of routes that share a rule, like "must be logged in", and merge them:

```rust
pub fn router(state: AppState, domain: &'static str) -> Router {
    let guest = Router::new()
        .resource("/session", |r| r.new(session::new).create(session::create).destroy(session::destroy));

    let authenticated = Router::new()
        .resources("/books", |r| r.index(books::index).show(books::show))
        .layer(middleware::from_fn(ensure_permissions_checked))
        .layer(middleware::from_fn_with_state(state.clone(), authenticate_session::<User>));

    Router::new()
        .merge(guest)
        .merge(authenticated)
        .with_state(state)
}
```

A layer applies only to the routes declared before it in its own router, so a guest route can't end up behind the login by accident. Every group of signed-in routes also gets `ensure_permissions_checked`, which turns away a response from a handler that checked no permission. See [Authentication]({{ '/guides/authentication.html' | relative_url }}) and [Permissions]({{ '/guides/permissions.html' | relative_url }}).

To put a group under a common path, like an admin area, `nest` it:

```rust
let admin = Router::new()
    .resources("/users", |r| r.index(admin::users::index).destroy(admin::users::destroy))
    .layer(middleware::from_fn(ensure_permissions_checked))
    .layer(middleware::from_fn_with_state(state.clone(), authenticate_session::<Admin>));

Router::new().nest("/admin", admin)
```

The handlers then live in a matching module, `blog/src/handlers/admin/users.rs`, and the routes are `/admin/users` and `/admin/users/{id}`.

## Actions That Don't Fit

When you need an action beyond the seven, first look for a resource hiding in it. Publishing a book is creating a publication:

```rust
.resource("/books/{id}/publication", |r| r.create(publications::create).destroy(publications::destroy))
```

`POST /books/1/publication` publishes the book, and `DELETE` unpublishes it. The handlers read the book's id with `Path(id): Path<i64>`, as `show` does. Each new resource gets its own handler file with the standard actions, which keeps every file small and predictable.

When there really is no resource, declare a single route. Use Websnob's `get` and `post`, which run the handler on the thread pool like a resource does:

```rust
use websnob::spawn_blocking::{get, post};

.route("/books/{id}/cover.png", get(books::cover))
```

## Everything Else

The application router also:

* serves static files under `/static`; see [Frontend Without a Framework]({{ '/guides/frontend.html' | relative_url }}),
* answers unknown paths with a 404 page,
* wraps every route in Websnob's security middleware; see [Security Defaults]({{ '/guides/security.html' | relative_url }}).

`websnob new` sets all of this up.

## Testing Routes

Every time a test loads a page, Websnob checks that each link and form on it leads to a real route. A typo in a template's URL fails the test that renders it.

To check a route directly, use `validate_route`:

```rust
#[tokio::test]
async fn test_route_validation() {
    TestApp::validate_route("/books").await;
    TestApp::validate_route("/books/new").await;
    TestApp::validate_route("/books/1").await;
    TestApp::validate_route("/books/1/edit").await;
}
```

It panics with "No route for" when nothing answers the path.
