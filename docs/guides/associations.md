---
layout: guide
title: Associations
description: Join related tables, and save a parent's child records from one form.
---

<div class="intro" markdown="1">
After reading this guide, you will know:

* How to connect tables with foreign keys.
* How to load related records, and avoid a query per row.
* How to save a many-to-many association from a form of checkboxes.
* What happens when you delete a record others point to.
</div>

* TOC
{:toc}

## Foreign Keys

Associations start in the database. A book belongs to an author through a foreign key:

```sql
CREATE TABLE authors (
  id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  name TEXT NOT NULL
);

CREATE TABLE books (
  id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  author_id BIGINT NOT NULL REFERENCES authors (id),
  title TEXT NOT NULL
);

CREATE INDEX books_author_id_idx ON books (author_id);
```

PostgreSQL doesn't index foreign keys for you. Add the index, or finding an author's books reads the whole table.

When you regenerate `schema.rs`, Diesel sees the foreign key and adds a line that lets you join the two tables:

```rust
diesel::joinable!(books -> authors (author_id));
```

The models need nothing special. A `Book` has an `author_id: i64` like any other column.

## Loading Related Records

To load one book's author, or one author's books, query by the key:

```rust
let author = authors::table.find(book.author_id).first::<Author>(&mut *conn)?;

let books = books::table
    .filter(books::author_id.eq(author.id))
    .order(books::title)
    .load::<Book>(&mut *conn)?;
```

## Joins for Lists

A list of books that shows each author's name needs data from both tables. Don't load the books and then each book's author: that's one query per row. Join, and select only the columns the page shows into a struct made for it:

```rust
#[derive(Queryable, Serialize)]
struct BookRow {
    id: i64,
    title: String,
    author_name: String,
}

let rows: Vec<BookRow> = books::table
    .inner_join(authors::table)
    .select((books::id, books::title, authors::name))
    .order(books::title)
    .load(&mut *conn)?;
```

A row struct like this lives next to its handler, not in the models crate: it describes one page, not a table.

When the parent may be missing, because the foreign key is nullable, use `left_join`. The parent's columns then come back as `Option`s:

```rust
.left_join(authors::table)
.select((books::id, books::title, authors::name.nullable()))
```

To load the children of many parents at once, fetch them in one query with `eq_any`, and group them in Rust:

```rust
let author_ids: Vec<i64> = authors.iter().map(|a| a.id).collect();
let books = books::table
    .filter(books::author_id.eq_any(&author_ids))
    .load::<Book>(&mut *conn)?;
```

## Many-to-Many

Books have many tags, and tags have many books. The association is a table of its own, with a row for each pair:

```sql
CREATE TABLE book_tags (
  id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  book_id BIGINT NOT NULL REFERENCES books (id) ON DELETE CASCADE,
  tag_id BIGINT NOT NULL REFERENCES tags (id),
  CONSTRAINT book_tags_book_id_tag_id_unique UNIQUE (book_id, tag_id)
);
```

The unique constraint makes sure a book can't have the same tag twice, whatever the application does.

### Saving From a Form

The book form shows a checkbox for each tag, all with the same name:

```html
{% raw %}{% for tag in tags %}
  <label>
    <input type="checkbox" name="tag_ids" value="{{ tag.id }}" class="checkbox"
           {% if book_tag_ids is containing(tag.id) %}checked{% endif %}>
    {{ tag.name }}
  </label>
{% endfor %}{% endraw %}
```

The handlers pass the template `tags`, and `book_tag_ids`, the ids of the book's tags: an empty list on the new page, since Tera refuses a test on a variable that isn't there.

The form's struct receives the ticked values as strings. `default` makes the list empty when nothing is ticked:

```rust
#[serde(default)]
#[garde(skip)]
pub tag_ids: Vec<String>,
```

To save the ticked tags, `impl_sync_associations!` generates a function that makes the join table match a list. It deletes the rows that are no longer ticked, inserts the ones that are new, and leaves the rest alone:

```rust
websnob::impl_sync_associations!(
    sync_book_tags, // the function to generate
    book_tags,      // the join table
    book_id,        // the column pointing to the parent
    tag_id,         // the column that tells children apart
    NewBookTag      // the Insertable struct for a row
);
```

Call it in the same transaction that saves the book, so a failure leaves neither half saved:

```rust
let tag_ids = form.tag_ids.clone();
let new_book = form.into_new();
conn.transaction(|conn| {
    let book = new_book.create(conn)?;
    let tags: Vec<NewBookTag> = tag_ids
        .iter()
        .filter_map(|id| id.parse().ok())
        .map(|tag_id| NewBookTag { book_id: book.id, tag_id })
        .collect();
    sync_book_tags(book.id, &tags, conn)?;
    Ok::<_, AppError>(book)
})?;
```

`into_new` takes the form by value, which is why the ids are read first. The update handler calls the same function with the edited list.

## Deleting

What happens to a book's tags, or an author's books, when you delete the parent is a rule, so it belongs in the database, on the foreign key:

* `ON DELETE CASCADE` deletes the children too. Use it for rows that mean nothing without their parent, like `book_tags`.
* The default refuses the delete while children exist. Use it for records that matter on their own, like books.

When a delete is refused, map the foreign key's constraint to a message, like any other constraint. PostgreSQL names it `<table>_<column>_fkey`:

```rust
("books_author_id_fkey", "This author still has books", None),
```

See [Validations]({{ '/guides/validations.html' | relative_url }}) for how constraint mappings work.

## Testing Associations

Create the parent first, then the children pointing to it:

```rust
let author = NewAuthor::default().create(&mut app.conn()).unwrap();
let book = NewBook { author_id: author.id, ..Default::default() }
    .create(&mut app.conn())
    .unwrap();
```

To test a form of checkboxes, tick them by name and value:

```rust
app.login("user")
    .get(&format!("/books/{}/edit", book.id)).await
    .check_checkbox_value("tag_ids", &tag.id.to_string())
    .click_button("Update").await;
```
