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

Write the rules in `blog/src/permissions.rs`, as functions on a `Permit` type. Each takes a record and the user, and returns what the user may do with it:

```rust
use websnob::permissions::Permissions;

pub struct Permit;

#[websnob::permit]
impl Permit {
    pub fn book(book: &Book, auth: &User) -> Permissions {
        let is_owner = book.owner_id == auth.id;
        Permissions::new()
            .allow("read", is_owner || book.published)
            .allow("write", is_owner)
            .allow("delete", is_owner && !book.published)
    }
}
```

Because every rule is in one file, you can read who may do what without opening a single handler.

## Checking in a Handler

Load the record, then check:

```rust
pub fn edit(Path(id): Path<i64>, auth: Auth<User>, templates: Templates, mut conn: DbConn) -> Result<impl IntoResponse, AppError> {
    let book = books::table.find(id).first::<Book>(&mut *conn)?;
    Permit::book(&book, &auth).check("write")?;

    Ok(templates.html("books/edit.html", json!({ "book": book })))
}
```

`check` answers with a 403 when the user may not. Check before you change anything: in `update` and `destroy`, load and check first, then write.

To check a record before it exists, give it a rule of its own and check the values from the form, so a user can't create a book in someone else's name:

```rust
pub fn new_book(book: &NewBook, auth: &User) -> Permissions {
    Permissions::new().allow("write", book.owner_id == auth.id)
}
```

To show or hide a button, pass the answer to the template:

```rust
let permissions = Permit::book(&book, &auth);
permissions.check("read")?;
Ok(templates.html("books/show.html", json!({ "book": book, "can_delete": permissions.can("delete") })))
```

Hiding the button is only for the user's sake. The `destroy` handler still checks.

## Lists

A list can't check each record after loading it: pagination and counts would be wrong. Instead, start the query from a function that returns only the records the user may see. Put these on a `Permitted` type in the same file:

```rust
pub struct Permitted;

#[websnob::permit]
impl Permitted {
    pub fn books(auth: &User) -> books::BoxedQuery<'static, Pg> {
        books::table.filter(books::owner_id.eq(auth.id)).into_boxed()
    }
}
```

```rust
pub fn index(Query(params): Query<IndexParams>, auth: Auth<User>, templates: Templates, mut conn: DbConn) -> Result<impl IntoResponse, AppError> {
    let books = Permitted::books(&auth)
        .filter(books::title.ilike(format!("%{}%", params.search)))
        .load::<Book>(&mut *conn)?;
    ...
}
```

Anything filtered or sorted afterwards stays within what the user may see.

## Forgetting Is an Error

The `#[websnob::permit]` attribute marks the request as checked whenever one of its functions is called. The `ensure_permissions_checked` layer refuses a response from a handler that called none. A new app has it on every signed-in route, with a `permissions.rs` whose rules let every signed-in user at every item; change them when your records get owners:

```rust
let authenticated = Router::new()
    .resources("/books", |r| r.index(books::index).show(books::show).edit(books::edit))
    .layer(middleware::from_fn(ensure_permissions_checked))
    .layer(middleware::from_fn_with_state(state.clone(), authenticate_session::<User>));
```

If a handler answers with a page or a redirect without calling any rule, the user gets a 403 with "Permission check not performed." instead. A new handler with no check fails the first time a test calls it, not after someone has seen data they shouldn't.

When a page really is open to every signed-in user, say so explicitly by calling a rule and marking it checked:

```rust
Permit::new_book(&book, &auth).checked();
```

`checked` records the check without refusing anything. Use it only where everyone may see the page, like an empty form: the request that saves it still checks.

## Testing Permissions

For every handler that loads a record by id, test that another user's record is refused:

```rust
#[tokio::test]
async fn test_cannot_edit_another_users_book() {
    let mut app = TestApp::new().await;
    let book = NewBook { owner_id: other_user(&mut app).id, ..Default::default() }
        .create(&mut app.conn())
        .unwrap();

    app.login("user").get(&format!("/books/{}/edit", book.id)).await;
    assert_eq!(app.status(), 403);
}
```

And for lists, test that another user's records don't appear:

```rust
app.login("user").get("/books").await;
assert!(!app.has_text(&other_users_book.title));
```

The rules themselves are plain functions, so test the subtle ones directly too, like which states of a book allow deleting it.
