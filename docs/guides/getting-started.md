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

A new app is a copy of `demo`, the template app that comes with Websnob. From the root folder of the workspace that holds the Websnob crates, run:

```bash
$ websnob new blog
```

This copies the template to two new crates, `blog`, the web application, and `blog_models`, its models, with every `demo` renamed to `blog`. It adds both to the workspace's `members`, and generates a `MASTER_KEY` and an encrypted settings file with a development and a test database URL. [Anatomy of an App]({{ '/guides/anatomy.html' | relative_url }}) walks through every file.

The template is built into the `websnob` command. When the workspace has a `demo/` folder of its own, `websnob new` copies that instead, so changes you make to the demo show up in the next new app.

The new app isn't empty. It has users who can sign in and out, a list of items to create, edit and delete, and tests for all of it. Use it as a working example while you add your own resources, and delete the items when you no longer need them.

Every command in this guide runs from the workspace's root folder. To make `cargo run` and the `websnob` commands pick `blog` without naming it, make it the workspace's default:

```toml
[workspace]
default-members = ["blog"]
```

Otherwise, add `-p blog` to the `cargo` commands and `--project blog` to the `websnob` commands. See [Multiple Apps in One Workspace]({{ '/guides/multiple-apps.html' | relative_url }}).

## Running It

Start the server:

```bash
$ cargo run
```

The first start creates the development database. Open http://localhost:3000 and you will see the welcome page. To have someone to sign in as, and a few items to look at, seed the database:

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

There's nothing to do for the test database: the tests rebuild it from `schema.sql` whenever it changes. See [Migrations]({{ '/guides/migrations.html' | relative_url }}).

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

What the user submits is a separate struct, the form, with the validation rules:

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

## Handlers

Add `blog/src/handlers/books.rs`, with one function per action. Handlers are plain, synchronous functions:

```rust
use axum::extract::Path;
use axum::response::{IntoResponse, Response};
use axum_extra::extract::cookie::CookieJar;
use diesel::prelude::*;
use serde_json::json;
use websnob::db::DbConn;
use websnob::flash::redirect_with_flash;
use websnob::json_or_form::JsonOrForm;

use crate::app_error::AppError;
use crate::models::{Book, BookForm};
use crate::schema::books;
use crate::templates::Templates;

pub fn index(templates: Templates, mut conn: DbConn) -> Result<impl IntoResponse, AppError> {
    let books = books::table.order(books::title).load::<Book>(&mut *conn)?;
    Ok(templates.html("books/index.html", json!({ "books": books })))
}

pub fn new(templates: Templates) -> impl IntoResponse {
    templates.html("books/new.html", &())
}

pub fn create(jar: CookieJar, mut conn: DbConn, JsonOrForm(form): JsonOrForm<BookForm>) -> Result<Response, AppError> {
    form.into_new().create(&mut *conn)?;
    Ok(redirect_with_flash(jar, "/books", "Book created."))
}

pub fn edit(Path(id): Path<i64>, templates: Templates, mut conn: DbConn) -> Result<impl IntoResponse, AppError> {
    let book = books::table.find(id).first::<Book>(&mut *conn)?;
    Ok(templates.html("books/edit.html", json!({ "book": book })))
}

pub fn update(
    jar: CookieJar,
    Path(id): Path<i64>,
    mut conn: DbConn,
    JsonOrForm(form): JsonOrForm<BookForm>,
) -> Result<Response, AppError> {
    diesel::update(books::table.find(id)).set(&form.into_new()).get_result::<Book>(&mut *conn)?;
    Ok(redirect_with_flash(jar, "/books", "Book updated."))
}

pub fn destroy(jar: CookieJar, Path(id): Path<i64>, mut conn: DbConn) -> Result<Response, AppError> {
    diesel::delete(books::table.find(id)).get_result::<Book>(&mut *conn)?;
    Ok(redirect_with_flash(jar, "/books", "Book deleted."))
}
```

Invalid input never reaches `create`: `JsonOrForm` validates the form first and answers with a 422. A duplicate title gets past the form, and the database refuses it; the `?` turns that into a 422 with the message from `CONSTRAINTS`. An unknown `id` becomes a 404. See [Handlers]({{ '/guides/handlers.html' | relative_url }}).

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

{% block title %}Books - Blog{% endblock %}

{% block content %}
  <h1>Books</h1>
  <a href="/books/new">New Book</a>

  <table>
    {% for book in books %}
      <tr>
        <td>{{ book.title }}</td>
        <td><a href="/books/{{ book.id }}/edit">Edit</a></td>
        <td>
          <form data-method="DELETE" action="/books/{{ book.id }}">
            <button type="submit">Delete</button>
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

{% block content %}
  <h1>New Book</h1>
  <form method="POST" action="/books">
    <label for="title">Title</label>
    <input type="text" id="title" name="title" required>
    <span class="hidden" id="title-error"></span>

    <button type="submit">Create</button>
  </form>
{% endblock %}{% endraw %}
```

The items' templates in `blog/views/items/` show the same pages styled with DaisyUI, with search, sorting and pagination. `edit.html` is the same form, with `data-method="PUT"`, `action="/books/{{ book.id }}"`, the title filled in and an "Update" button. See [Templates and Layouts]({{ '/guides/templates.html' | relative_url }}) and [Forms]({{ '/guides/forms.html' | relative_url }}).

To find the page, add a link to the navigation bar in `blog/views/base.html`, next to the one to the items:

```html
{% raw %}<li><a href="/books">Books</a></li>{% endraw %}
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
        assert_eq!(app.status(), 401);
    }
}
```

Run them:

```bash
$ cargo test books::
```

The tests run against a real PostgreSQL database, each in a transaction that's rolled back at the end, so they don't see each other's books. They also check that every link and form on every page they load leads to a real route. See [Testing Websnob Applications]({{ '/guides/testing.html' | relative_url }}).

## Where Next

* [The Websnob Way]({{ '/guides/the-websnob-way.html' | relative_url }}): the ideas behind what you just did.
* [Permissions]({{ '/guides/permissions.html' | relative_url }}): let users see only their own books.
* [Querying]({{ '/guides/querying.html' | relative_url }}): search, sort and paginate the list.
* [Deploying]({{ '/guides/deploying.html' | relative_url }}): put it on a server.
