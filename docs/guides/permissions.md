---
layout: guide
title: Permissions
description: Decide who may do what, and let Websnob refuse any handler that forgot to check.
---

<div class="intro" markdown="1">
After reading this guide, you will know:

* Where permission rules live.
* How a handler checks a permission for one record.
* How lists show only what a user may see.
* How Websnob refuses a handler that never checked.
* How to test permissions.
</div>

* TOC
{:toc}

## Authentication Is Not Enough

[Authentication]({{ '/guides/authentication.html' | relative_url }}) tells you who the user is. It doesn't tell you whether they may see book 42. A handler that loads a record by the id in its URL, and forgets to check who owns it, shows any user's record to anyone who changes the number.

Websnob makes that mistake hard: permission rules live in one file, and a handler that never checks a permission fails.

## Rules in One Place

Write the rules in `blog_models/src/permissions.rs`, in one `permit_model!` block. Each arm names a model, binds it, and lists what the signed-in user may do with it:

```rust
use websnob::permissions::Allow::*;

use crate::models::{Book, NewBook, User};

websnob::permit_model! {
    (auth: &User) {
        // Anyone may read a published book; only its owner changes it, and deletes it while it's a draft.
        Book(book) => {
            let is_owner = book.owner_id == auth.id;
            let is_published = book.published_at.is_some();
            let mut allowed = Vec::new();
            if is_owner || is_published { allowed.extend([Index, Show]); }
            if is_owner { allowed.push(Update); }
            if is_owner && !is_published { allowed.push(Destroy); }
            allowed
        },
        NewBook(book) => (book.owner_id == auth.id).then_some(Create),
    }
}
```

An arm lists `Index`, `Show`, `Create`, `Update` and `Destroy`, or the shorthands `Read` (index and show), `Write` (create, update and destroy) and `All`. A form goes with what saving it does, so `New` is allowed wherever `Create` is, and `Edit` wherever `Update` is: a user never sees a form they can't send. An arm gives an array, a `Vec` or an `Option`, whichever reads best.

The rules live in the models crate because they are implementations of a websnob trait for your models, which Rust only allows in the crate that defines them. Because every rule is in one file, you can read who may do what without opening a single handler.

## Checking in a Handler

Load the record, then check:

```rust
pub fn edit(Path(id): Path<i64>, auth: Auth<User>, templates: Templates, mut conn: DbConn) -> Result<impl IntoResponse, AppError> {
    let book = books::table.find(id).first::<Book>(&mut *conn)?;
    auth.permit(&book)?;

    Ok(templates.html("books/edit.html", json!({ "book": book })))
}
```

`auth.permit` takes the verb from the route: every route `resources` and `resource` add carries its action, here `Edit`. It answers with a 404 when the user may not even see the record, so they can't tell it exists, and with a 403 when they may see it but not do this. Check before you change anything: in `update` and `destroy`, load and check first, then write.

A record that doesn't exist yet is checked as the model it will be inserted as. Don't take the owner from the form: set it from the signed-in user, with `form.into_new(auth.id)`, so a user can't create a book in someone else's name. See [Models and Diesel]({{ '/guides/models.html' | relative_url }}).

```rust
let new_book = form.into_new(auth.id);
auth.permit(&new_book)?;
new_book.create(&mut *conn)?;
```

The `new` page checks the same rule, with an empty book for the user:

```rust
auth.permit(&NewBook { owner_id: auth.id, ..Default::default() })?;
```

A route added with `.route(...)` has no action of its own, so `auth.permit` answers with an error that says so. Give the verb there instead:

```rust
auth.permit_verb(&export, Verb::Show)?;
```

`permit_verb`, `permits_verb` and `can` come from the `Authable` trait, so a handler using them imports `websnob::auth::Authable`, and `websnob::permissions::Verb`.

## Showing a Button

To show or hide a button, ask the rule with `can`, which doesn't count as the request's check:

```rust
auth.permit(&book)?;
Ok(templates.html("books/show.html", json!({ "book": book, "can_delete": auth.can(&book, Verb::Destroy) })))
```

Hiding the button is only for the user's sake. The `destroy` handler still checks.

## Lists

Load only what the user may see, with the same condition the rule has, and check the page with `permits`:

```rust
pub fn index(Query(params): Query<IndexParams>, auth: Auth<User>, templates: Templates, mut conn: DbConn) -> Result<impl IntoResponse, AppError> {
    let books = books::table
        .filter(books::owner_id.eq(auth.id).or(books::published_at.is_not_null()))
        .filter(books::title.ilike(format!("%{}%", params.search)))
        .load::<Book>(&mut *conn)?;
    auth.permits(&books)?;
    ...
}
```

The filter is what keeps the others' drafts out, and pagination and counts right. `permits` checks every record on the page against the rule, so a filter that lets too much through answers with a 403 rather than showing it. An empty page passes.

## Forgetting Is an Error

`permit`, `permits` and their `_verb` forms mark the request as checked. The `ensure_permissions_checked` layer refuses a response from a handler that called none. A new app has it on every signed-in route, with rules that let every signed-in user read and change every item; change them when your records get owners:

```rust
let authenticated = Router::new()
    .resources("/books", |r| r.index(books::index).show(books::show).edit(books::edit))
    .layer(middleware::from_fn(ensure_permissions_checked))
    .layer(middleware::from_fn_with_state(state.clone(), authenticate_session::<User>));
```

If a handler answers with a page or a redirect without checking, the user gets a 403 with "Permission check not performed." instead. A new handler with no check fails the first time a test calls it, not after someone has seen data they shouldn't.

## Testing Permissions

For every handler that loads a record by id, test that another user's record is refused. `test_config.rs` has two helpers for this: `user(&mut app)` is the user `app.login("user")` signs in as, and `other_user(&mut app)` creates a user no test signs in as:

```rust
use crate::test_config::{TestApp, other_user, user};

#[tokio::test]
async fn test_cannot_edit_another_users_draft() {
    let mut app = TestApp::new().await;
    let owner_id = other_user(&mut app).id;
    let book = NewBook { owner_id, published_at: None, ..Default::default() }
        .create(&mut app.conn())
        .unwrap();

    app.login("user").get(&format!("/books/{}/edit", book.id)).await;
    assert_eq!(app.status(), 404);
}
```

Books the signed-in user owns, the ones most tests need, take `owner_id: user(&mut app).id`.

And for lists, test that another user's records don't appear:

```rust
app.login("user").get("/books").await;
assert!(!app.has_text(&other_users_draft.title));
```

The rules are plain trait implementations, so test the subtle ones directly too, with `can`, like which states of a book allow deleting it:

```rust
assert!(owner.can(&draft, Verb::Destroy));
assert!(!owner.can(&published, Verb::Destroy));
```
