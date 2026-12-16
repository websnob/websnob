---
layout: guide
title: Models and Diesel
description: Define models, and read and write them with Diesel.
---

<div class="intro" markdown="1">
After reading this guide, you will know:

* How Websnob models map to database tables.
* Websnob's naming conventions for models.
* How to create, read, update and delete records.
* What happens when a query fails.
</div>

* TOC
{:toc}

## What Is a Model?

A model is a Rust struct that matches a database table. Websnob uses [Diesel](https://diesel.rs) for this. Diesel is not an ORM in the Active Record sense: a model has no hidden state and no callbacks, and nothing touches the database unless you run a query. What Diesel adds is type checking: it knows your schema, so a query against a column that doesn't exist, or with the wrong type, doesn't compile.

## Where Models Live

`websnob new blog` creates two crates: `blog`, the web application, and `blog_models`, its models. Diesel's derives and `schema.rs` are slow to compile, so keeping them in their own crate means changing a handler or a template doesn't compile them again.

```
blog_models/src/
├── models/
│   ├── mod.rs
│   └── book.rs
├── schema.rs
└── schema.sql
```

* `models/` holds one file per model.
* `schema.rs` describes every table to Diesel. It is generated from your database; never edit it by hand.
* `schema.sql` is a dump of the database schema, written by `dbmate` after every migration.

How to change the schema and regenerate both files is covered in [Migrations]({{ '/guides/migrations.html' | relative_url }}).

## Keep Models Thin

A model describes data: its fields, its forms with their validation rules, and perhaps a `create` method. Business logic doesn't belong there. Put it in the handler when it's short, or in a service when it's long or shared, as a function in `blog/src/services/`:

```
blog/src/services/
├── publish_book.rs
└── calculate_royalties.rs
```

Thin models keep the models crate small and rarely changed, so it rarely needs compiling again.

## Naming Conventions

Model names are singular, table names are plural.

| | Example |
|---|---|
| Table | `books` |
| Model | `Book` |
| Model for inserting | `NewBook` |
| Model for updating | `UpdateBook` |
| Form for creating | `BookForm` |
| Form for updating | `UpdateBookForm` |
| File | `blog_models/src/models/book.rs` |

Every table has an `id` primary key, created as `BIGINT GENERATED ALWAYS AS IDENTITY`. Every time column is a `TIMESTAMPTZ`, never a `TIMESTAMP` without a time zone.

## Defining a Model

Given this table:

```sql
CREATE TABLE books (
  id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  title TEXT NOT NULL,
  published_at TIMESTAMPTZ,
  created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
```

Diesel generates this in `schema.rs`:

```rust
diesel::table! {
    books (id) {
        id -> Int8,
        title -> Text,
        published_at -> Nullable<Timestamptz>,
        created_at -> Timestamptz,
    }
}
```

Each table gets three structs: one for reading, one for inserting and one for updating.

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

#[derive(Insertable)]
#[diesel(table_name = books)]
pub struct NewBook {
    pub title: String,
    pub published_at: Option<DateTime<Utc>>,
}

#[derive(AsChangeset)]
#[diesel(table_name = books)]
pub struct UpdateBook {
    pub title: Option<String>,
    pub published_at: Option<Option<DateTime<Utc>>>,
}
```

* `Book` has every column, in the table's order. `Serialize` lets you pass it to a template or return it as JSON.
* `NewBook` leaves out what the database fills in: `id` and `created_at`.
* `UpdateBook` makes every field an `Option`. A field that is `None` leaves its column unchanged, so an update can change some fields and not others. A nullable column gets an `Option<Option<T>>`, so that `Some(None)` can set it to `NULL`.

Column types map to Rust types like this:

| PostgreSQL | Diesel | Rust |
|---|---|---|
| `BIGINT` | `Int8` | `i64` |
| `INTEGER` | `Int4` | `i32` |
| `TEXT`, `VARCHAR` | `Text`, `Varchar` | `String` |
| `BOOLEAN` | `Bool` | `bool` |
| `TIMESTAMPTZ` | `Timestamptz` | `DateTime<Utc>` |
| `DATE` | `Date` | `NaiveDate` |
| Any nullable column | `Nullable<T>` | `Option<T>` |

## Forms Are Separate Structs

`NewBook` and `UpdateBook` describe what goes into the table. What a user submits is described by two more structs, the forms:

```rust
use chrono::NaiveDate;
use serde::Deserialize;
use websnob::date_ext::NaiveDateExt;

#[derive(Deserialize, garde::Validate)]
pub struct BookForm {
    #[garde(length(min = 1, max = 200))]
    pub title: String,
    #[garde(skip)]
    #[serde(default, deserialize_with = "websnob::deserialize::empty_string_as_none")]
    pub published_on: Option<NaiveDate>,
}

#[derive(Deserialize, garde::Validate)]
pub struct UpdateBookForm {
    #[garde(inner(length(min = 1, max = 200)))]
    pub title: Option<String>,
    #[garde(skip)]
    #[serde(default, deserialize_with = "websnob::deserialize::empty_or_null_as_none_nested")]
    pub published_on: Option<Option<NaiveDate>>,
}

// Books have no time zone of their own, so their days are UTC days.
fn _start_of_utc_day(date: NaiveDate) -> DateTime<Utc> {
    date.start_of_day_in(chrono_tz::UTC).with_timezone(&Utc)
}

impl BookForm {
    pub fn into_new(self) -> NewBook {
        NewBook { title: self.title, published_at: self.published_on.map(_start_of_utc_day) }
    }
}

impl UpdateBookForm {
    pub fn into_update(self) -> UpdateBook {
        UpdateBook { title: self.title, published_at: self.published_on.map(|day| day.map(_start_of_utc_day)) }
    }
}
```

A date input left empty sends `""`, which isn't a date. `empty_string_as_none` reads it as `None`; in the update form, `empty_or_null_as_none_nested` reads it as `Some(None)`, which clears the date, while a field that isn't sent at all stays `None` and leaves it alone. See [Forms]({{ '/guides/forms.html' | relative_url }}).

A handler receives the form, which is deserialized and validated before the handler runs, and turns it into the model:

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

Keeping the two apart costs a struct and a conversion. It's worth it because the form and the table rarely agree for long:

* **The types differ.** The table stores a moment, `published_at`, but a date input sends a day, `published_on`. Which moment a day means depends on a time zone, so the conversion belongs in code, not in the parser. See [Forms]({{ '/guides/forms.html' | relative_url }}).
* **The form has fields the table doesn't**, like a list of tag checkboxes, a "Publish" button or a password confirmation.
* **The table has columns the user must not set**, like `owner_id`. If `NewBook` could be deserialized from a request, any user could post `owner_id=42` and create a book owned by someone else. A form can only carry the fields it declares, and the handler passes in the rest, so `into_new` takes them as arguments.

For that last case, `into_new` gets an argument for each column the handler fills in:

```rust
impl BookForm {
    pub fn into_new(self, owner_id: i64) -> NewBook {
        NewBook { title: self.title, owner_id, published_at: self.published_on.map(_start_of_utc_day) }
    }
}

let new_book = form.into_new(auth.id);
```

The validation rules live on the forms, because they check what the user sent. See [Validations]({{ '/guides/validations.html' | relative_url }}).

## Getting a Connection

A handler gets a database connection by taking a `DbConn` argument. Pass it to Diesel as `&mut *conn`:

```rust
use websnob::db::DbConn;

pub fn show(Path(id): Path<i64>, auth: Auth<User>, mut conn: DbConn) -> Result<impl IntoResponse, AppError> {
    let book = books::table.find(id).first::<Book>(&mut *conn)?;
    auth.permit(&book)?;
    Ok(Json(book))
}
```

The connection comes from a pool and goes back when the handler returns. In tests, `app.conn()` gives you the test's own connection, inside its transaction.

## Create

Insert a `NewBook`, and get the inserted row back as a `Book`:

```rust
let book = diesel::insert_into(books::table)
    .values(&new_book)
    .get_result::<Book>(&mut *conn)?;
```

Most models give `NewBook` a `create` method, which reads well in handlers and tests:

```rust
impl NewBook {
    pub fn create(self, conn: &mut PgConnection) -> QueryResult<Book> {
        diesel::insert_into(books::table).values(&self).get_result(conn)
    }
}
```

## Read

```rust
// One record by primary key
let book = books::table.find(id).first::<Book>(&mut *conn)?;

// All records matching a filter, in order
let published = books::table
    .filter(books::published_at.is_not_null())
    .order(books::title)
    .load::<Book>(&mut *conn)?;

// A count
let total: i64 = books::table.count().get_result(&mut *conn)?;
```

Searching, sorting and paginating are covered in [Querying]({{ '/guides/querying.html' | relative_url }}).

## Update

Apply an `UpdateBook` to one record:

```rust
let book = diesel::update(books::table.find(id))
    .set(&update_book)
    .get_result::<Book>(&mut *conn)?;
```

## Delete

```rust
diesel::delete(books::table.find(id)).get_result::<Book>(&mut *conn)?;
```

Using `get_result` rather than `execute` makes deleting a record that doesn't exist an error, instead of quietly deleting nothing.

## When a Query Fails

Diesel errors convert into your application's `AppError`, so `?` is all a handler needs:

* A record that isn't found becomes a **404**.
* A broken constraint, like a duplicate title, becomes a **422** with a message for the form field, if you have mapped the constraint. See [Validations]({{ '/guides/validations.html' | relative_url }}).
* Anything else becomes a **500**, reported to your monitoring service.

## Defaults for Tests

Give each `New` model a `Default`, so tests can create a record by naming only the fields they care about:

```rust
impl Default for NewBook {
    fn default() -> Self {
        Self {
            title: "Dune".into(),
            published_at: Some(websnob::clock::now()),
        }
    }
}
```

```rust
let book = NewBook { title: "Emma".into(), ..Default::default() }
    .create(&mut app.conn())
    .unwrap();
```

TIP: Use `websnob::clock::now()` rather than `Utc::now()` for the current time, in models and everywhere else. Tests can freeze it; see [Testing Time]({{ '/guides/testing-time.html' | relative_url }}).
{: .tip}
