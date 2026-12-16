---
layout: guide
title: Getting Started
description: Create your first Websnob app and a fully tested CRUD resource.
---

<div class="intro" markdown="1">
After reading this guide, you will know:

* How to create a new Websnob application and run it.
* How to add a resource: a migration, a model, handlers, routes and templates.
* How to test every route of that resource.
</div>

* TOC
{:toc}

This guide assumes you have installed the tools from [Installing Websnob]({{ '/guides/installing.html' | relative_url }}).

## Creating the App

A new app is a copy of `demo`, the template app that comes with Websnob. From the folder you keep your projects in, run:

```bash
$ websnob new blog
$ cd blog
```

This creates a `blog` folder holding a Cargo workspace with two crates: `blog`, the web application, and `blog_models`, its models, with every `demo` renamed to `blog`. They take the Websnob crates from crates.io. It also generates `blog/MASTER_KEY` and `blog/secrets.encrypted`, an encrypted settings file with a development and a test database URL. The `.gitignore` keeps `MASTER_KEY` out of git: keep a copy somewhere safe, because without it the secrets can't be read. [Anatomy of an App]({{ '/guides/anatomy.html' | relative_url }}) walks through every file.

The `blog` folder is a new git repository. Make the first commit now, so that `/version` reports it:

```bash
$ git add -A
$ git commit -m "New app"
```

The template is built into the `websnob` command. Run from the root of an existing workspace, `websnob new` adds the two crates to it instead, and when that workspace has a `demo/` folder of its own, copies that, so changes you make to the demo show up in the next new app. Run from a folder somewhere below a workspace, it asks whether to add the app to that workspace or to make a workspace of its own. See [Multiple Apps in One Workspace]({{ '/guides/multiple-apps.html' | relative_url }}).

The new app isn't empty. It has users who can sign in and out, a list of items to create, edit and delete, and tests for all of it. Use it as a working example while you add your own resources, and delete the items when you no longer need them.

Every command in this guide runs from the workspace's root folder, the `blog` folder `websnob new` created. Its `Cargo.toml` makes `blog` the default member, so `cargo run` and the `websnob` commands pick it without naming it.

## Running It

Start the server:

```bash
$ cargo run
```

The first start creates the development database, `blog_dev`, and loads the schema into it. Open http://localhost:3000 and you will see the welcome page. To have someone to sign in as, and a few items to look at, seed the database:

```bash
$ websnob seed
```

Then sign in as `admin`, with the password `password`.

Run the tests:

```bash
$ cargo test
```

A new app already has tests: for the home page, signing in and out, every page of the items, the 404 page, the health check and `/version`. They pass before you change anything, and they should keep passing after.

## A Migration

You will build a list of books. Start with the table:

```bash
$ websnob secrets exec dev -- dbmate new create_books
```

Fill in the migration that was created in `blog/migrations/`:

```sql
-- migrate:up
CREATE TABLE books (
  id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  title TEXT NOT NULL CONSTRAINT books_title_unique UNIQUE,
  published_at TIMESTAMPTZ,
  created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- migrate:down
DROP TABLE books;
```

Apply it, and regenerate Diesel's schema:

```bash
$ websnob secrets exec dev -- dbmate up
$ websnob secrets exec dev -- sh -c 'diesel print-schema --config-file blog_models/diesel.toml > blog_models/src/schema.rs'
```

There's nothing to do for the test database: every test run rebuilds it from `schema.sql`, once, before the first test. See [Migrations]({{ '/guides/migrations.html' | relative_url }}).

## A Model

Add `blog_models/src/models/book.rs`. A model is a struct to read rows into, and one to insert them with:

```rust
use chrono::{DateTime, Utc};
use diesel::prelude::*;
use serde::Serialize;

use crate::schema::books;

#[derive(Queryable, Selectable, Serialize, Debug)]
#[diesel(table_name = books)]
#[diesel(check_for_backend(diesel::pg::Pg))]
pub struct Book {
    pub id: i64,
    pub title: String,
    pub published_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

#[derive(Insertable, AsChangeset)]
#[diesel(table_name = books)]
pub struct NewBook {
    pub title: String,
}

impl NewBook {
    pub fn create(self, conn: &mut PgConnection) -> QueryResult<Book> {
        diesel::insert_into(books::table).values(&self).get_result(conn)
    }
}
```

Export it from `blog_models/src/models/mod.rs`, next to the item:

```rust
mod book;
pub use book::*;
```

What the user submits is a separate struct, the form, with the validation rules. Add it to `book.rs` too:

```rust
#[derive(serde::Deserialize, garde::Validate)]
pub struct BookForm {
    #[garde(length(min = 1, max = 200))]
    pub title: String,
}

impl BookForm {
    pub fn into_new(self) -> NewBook {
        NewBook { title: self.title }
    }
}
```

The unique constraint needs a message a user can read. Add it to `CONSTRAINTS` in `blog/src/app_error.rs`:

```rust
("books_title_unique", "Title has already been taken", Some("title")),
```

`items_name_unique` and the other constraints of the items are already there, which shows the pattern. See [Models and Diesel]({{ '/guides/models.html' | relative_url }}) and [Validations]({{ '/guides/validations.html' | relative_url }}).

## Permissions

The routes for signed-in users are behind the `ensure_permissions_checked` layer: a handler that answers without checking a permission gets a 403 instead, so a forgotten check fails its test rather than showing someone data they shouldn't see. The rules live in `blog_models/src/permissions.rs`, one arm per model. For now, every signed-in user may do anything with any book. Add two arms to the `permit_model!` block already there, next to the items':

```rust
Book(_) => [All],
NewBook(_) => [Create],
```

And change the import at the top of the file to take in books too:

```rust
use crate::models::{Book, Item, NewBook, NewItem, User};
```

See [Permissions]({{ '/guides/permissions.html' | relative_url }}).

## Handlers

Add `blog/src/handlers/books.rs`, with one function per action. Handlers are plain, synchronous functions. Each one takes the signed-in user, `Auth<User>`, and checks a permission before it answers:

```rust
use axum::extract::Path;
use axum::response::{IntoResponse, Response};
use diesel::prelude::*;
use serde_json::json;
use websnob::auth::Auth;
use websnob::axum_extra::extract::cookie::CookieJar;
use websnob::db::DbConn;
use websnob::flash::redirect_with_flash;
use websnob::json_or_form::JsonOrForm;

use crate::app_error::AppError;
use crate::models::{Book, BookForm, NewBook, User};
use crate::schema::books;
use crate::templates::Templates;

pub fn index(auth: Auth<User>, templates: Templates, mut conn: DbConn) -> Result<impl IntoResponse, AppError> {
    let books = books::table.order(books::title).load::<Book>(&mut *conn)?;
    auth.permits(&books)?;
    Ok(templates.html("books/index.html", json!({ "books": books })))
}

pub fn new(auth: Auth<User>, templates: Templates) -> Result<impl IntoResponse, AppError> {
    auth.permit(&NewBook { title: String::new() })?;
    Ok(templates.html("books/new.html", &()))
}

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

pub fn edit(Path(id): Path<i64>, auth: Auth<User>, templates: Templates, mut conn: DbConn) -> Result<impl IntoResponse, AppError> {
    let book = books::table.find(id).first::<Book>(&mut *conn)?;
    auth.permit(&book)?;
    Ok(templates.html("books/edit.html", json!({ "book": book })))
}

pub fn update(
    jar: CookieJar,
    Path(id): Path<i64>,
    auth: Auth<User>,
    mut conn: DbConn,
    JsonOrForm(form): JsonOrForm<BookForm>,
) -> Result<Response, AppError> {
    let book = books::table.find(id).first::<Book>(&mut *conn)?;
    auth.permit(&book)?;
    diesel::update(books::table.find(id)).set(&form.into_new()).get_result::<Book>(&mut *conn)?;
    Ok(redirect_with_flash(jar, "/books", "Book updated."))
}

pub fn destroy(jar: CookieJar, Path(id): Path<i64>, auth: Auth<User>, mut conn: DbConn) -> Result<Response, AppError> {
    let book = books::table.find(id).first::<Book>(&mut *conn)?;
    auth.permit(&book)?;
    diesel::delete(books::table.find(id)).get_result::<Book>(&mut *conn)?;
    Ok(redirect_with_flash(jar, "/books", "Book deleted."))
}
```

`new` only shows an empty form, so it records the check with `checked()` instead of refusing anyone; `create` is where the rule is enforced. Invalid input never reaches `create`: `JsonOrForm` validates the form first and answers with a 422. A duplicate title gets past the form, and the database refuses it; the `?` turns that into a 422 with the message from `CONSTRAINTS`. An unknown `id` becomes a 404. See [Handlers]({{ '/guides/handlers.html' | relative_url }}).

## Routes

Declare the module in `blog/src/handlers/mod.rs`:

```rust
pub mod books;
```

In `blog/src/router.rs`, add the resource to the router for signed-in users, next to `/items`:

```rust
.resources("/books", |r| {
    r.index(books::index)
        .new(books::new)
        .create(books::create)
        .edit(books::edit)
        .update(books::update)
        .destroy(books::destroy)
})
```

See [Routing and Resources]({{ '/guides/routing.html' | relative_url }}).

## Templates

Add `blog/views/books/index.html`:

```html
{% raw %}{% extends "base.html" %}

{% block title %}Books - {{ app_name }}{% endblock %}
{% block nav %}{% set_global active_nav = "books" %}{% endblock %}

{% block content %}
  <div class="flex justify-between items-center mb-4">
    <h1 class="text-2xl font-bold">Books</h1>
    <a href="/books/new" class="btn btn-primary btn-sm">New Book</a>
  </div>

  <table class="table">
    {% for book in books %}
      <tr>
        <td>{{ book.title }}</td>
        <td><a href="/books/{{ book.id }}/edit" class="btn btn-ghost btn-xs">Edit</a></td>
        <td>
          <form data-method="DELETE" action="/books/{{ book.id }}">
            <button type="submit" class="btn btn-error btn-xs">Delete</button>
          </form>
        </td>
      </tr>
    {% endfor %}
  </table>
{% endblock %}{% endraw %}
```

And `blog/views/books/new.html`:

```html
{% raw %}{% extends "base.html" %}

{% block title %}New Book - {{ app_name }}{% endblock %}
{% block nav %}{% set_global active_nav = "books" %}{% endblock %}

{% block content %}
  <h1 class="text-2xl font-bold mb-4">New Book</h1>
  <form method="POST" action="/books" class="max-w-md space-y-4">
    <label class="label" for="title">Title</label>
    <input type="text" id="title" name="title" class="input input-bordered w-full" required>
    <span class="label text-error text-xs hidden" id="title-error"></span>

    <button type="submit" class="btn btn-primary">Create</button>
  </form>
{% endblock %}{% endraw %}
```

And `blog/views/books/edit.html`, the same form for an existing book:

```html
{% raw %}{% extends "base.html" %}

{% block title %}Edit Book - {{ app_name }}{% endblock %}
{% block nav %}{% set_global active_nav = "books" %}{% endblock %}

{% block content %}
  <h1 class="text-2xl font-bold mb-4">Edit Book</h1>
  <form data-method="PUT" action="/books/{{ book.id }}" class="max-w-md space-y-4">
    <label class="label" for="title">Title</label>
    <input type="text" id="title" name="title" value="{{ book.title }}" class="input input-bordered w-full" required>
    <span class="label text-error text-xs hidden" id="title-error"></span>

    <button type="submit" class="btn btn-primary">Update</button>
  </form>
{% endblock %}{% endraw %}
```

The classes come from Tailwind CSS and DaisyUI, which ship with the app, so there's nothing to build. Each form has a hidden `title-error` span: when the server answers with a 422, Websnob's JavaScript puts the message there and shows it. The items' templates in `blog/views/items/` add search, sorting and pagination. See [Templates and Layouts]({{ '/guides/templates.html' | relative_url }}) and [Forms]({{ '/guides/forms.html' | relative_url }}).

To find the page, add a link to the navigation bar in `blog/views/base.html`, next to the one to the items. It's inside `{% raw %}{% if current_user %}{% endraw %}`, so it shows only when you're signed in, and it's highlighted on the pages that set `active_nav` to `"books"` in their `nav` block:

```html
{% raw %}<li><a href="/books"{% if active_nav is defined and active_nav == "books" %} class="menu-active"{% endif %}>Books</a></li>{% endraw %}
```

Restart the server and open http://localhost:3000/books. Templates reload while you work, so from now on a change to a view shows up when you refresh.

## Tests

Every route gets a test. Add them at the bottom of `books.rs`. Each test signs in, uses the pages like a user would, and checks the result:

```rust
#[cfg(test)]
mod tests {
    use diesel::prelude::*;

    use crate::models::{Book, NewBook};
    use crate::schema::books;
    use crate::test_config::TestApp;

    // A random title, so tests running at the same time never wait on each other's unique titles.
    fn create_book(app: &mut TestApp) -> Book {
        NewBook { title: format!("Book {}", rand::random::<u64>()) }.create(&mut app.conn()).unwrap()
    }

    #[tokio::test]
    async fn test_index() {
        let mut app = TestApp::new().await;
        let book = create_book(&mut app);

        app.login("user").get("/books").await;

        assert_eq!(app.status(), 200);
        assert!(app.has_text(&book.title));
    }

    #[tokio::test]
    async fn test_new_create() {
        let mut app = TestApp::new().await;

        app.login("user")
            .get("/books/new").await
            .fill_input("title", "Dune")
            .click_button("Create").await;

        assert!(app.has_text("Book created."));
        let count: i64 = books::table.filter(books::title.eq("Dune")).count().get_result(&mut *app.conn()).unwrap();
        assert_eq!(count, 1);
    }

    #[tokio::test]
    async fn test_edit_update() {
        let mut app = TestApp::new().await;
        let book = create_book(&mut app);

        app.login("user")
            .get(&format!("/books/{}/edit", book.id)).await
            .fill_input("title", "Emma")
            .click_button("Update").await;

        assert!(app.has_text("Book updated."));
        let book = books::table.find(book.id).first::<Book>(&mut *app.conn()).unwrap();
        assert_eq!(book.title, "Emma");
    }

    #[tokio::test]
    async fn test_destroy() {
        let mut app = TestApp::new().await;
        create_book(&mut app);

        app.login("user").get("/books").await.click_button("Delete").await;

        assert!(app.has_text("Book deleted."));
    }

    #[tokio::test]
    async fn test_duplicate_title() {
        let mut app = TestApp::new().await;
        let other = create_book(&mut app);

        app.login("user")
            .get("/books/new").await
            .fill_input("title", &other.title)
            .click_button("Create").await;

        assert_eq!(app.status(), 422);
        assert_eq!(app.json()["errors"][0]["message"], "Title has already been taken");
    }

    #[tokio::test]
    async fn test_signed_out() {
        let mut app = TestApp::new().await;
        app.get("/books").await;
        assert!(app.has_button("Sign in"));
    }
}
```

Run them:

```bash
$ cargo test books::
```

The tests run against a real PostgreSQL database, each in a transaction that's rolled back at the end, so they don't see each other's books. They also check that every link and form on every page they load leads to a real route. `test_signed_out` ends on the sign-in page: a signed-out visitor who opens a page for signed-in users is sent there, and back to the page after signing in. See [Testing Websnob Applications]({{ '/guides/testing.html' | relative_url }}).

## Where Next

* [The Websnob Way]({{ '/guides/the-websnob-way.html' | relative_url }}): the ideas behind what you just did.
* [Permissions]({{ '/guides/permissions.html' | relative_url }}): let users see only their own books.
* [Querying]({{ '/guides/querying.html' | relative_url }}): search, sort and paginate the list.
* [Deploying]({{ '/guides/deploying.html' | relative_url }}): put it on a server.
