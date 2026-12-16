---
layout: guide
title: Querying
description: Filter, search, sort and paginate, and keep queries fast on large tables.
---

<div class="intro" markdown="1">
After reading this guide, you will know:

* How to build an index page with search, sorting and pagination.
* How to read query parameters into a typed struct.
* How to keep queries fast when a table has millions of rows.
</div>

* TOC
{:toc}

## Query Parameters

An index page reads its search, sort and page from the URL, like `/books?search=dune&sort=title&page=2`. Declare them as a struct, with a default for each, so `/books` alone works too:

```rust
#[derive(Deserialize)]
pub struct IndexParams {
    #[serde(default = "websnob::one")]
    page: i64,
    #[serde(default)]
    search: String,
    #[serde(default)]
    sort: String,
    #[serde(default)]
    desc: bool,
}

pub fn index(
    Query(params): Query<IndexParams>,
    auth: Auth<User>,
    templates: Templates,
    mut conn: DbConn,
) -> Result<impl IntoResponse, AppError> {
    ...
}
```

Every list query in an index filters to the books this user may see, and the handler checks the page it loaded with `auth.permits(&books)`. See [Permissions]({{ '/guides/permissions.html' | relative_url }}).

`websnob::one` returns `1`, so the page starts at the first.

## Filtering and Searching

`filter` adds a `WHERE` condition. Calling it again adds another, joined with `AND`:

```rust
let query = books::table
    .filter(books::published_at.is_not_null())
    .filter(books::pages.gt(100));
```

For a search box, `ilike` matches text without regard to case:

```rust
let filter = books::title.ilike(format!("%{}%", params.search));
```

Diesel sends the search text as a parameter, never pasted into the SQL, so it can't be used for SQL injection.

## Sorting

`impl_order_with!` lists the columns a user may sort by, and the column to use otherwise:

```rust
use crate::OrderWith;
use crate::schema::books;

websnob::impl_order_with!(books, id, "title" => title, "published_at" => published_at);
```

It implements the `OrderWith` trait, from your app's `lib.rs`, for the table's boxed query. An unknown `sort` value falls back to the default column, so a hand-edited URL can't sort by a column you didn't list:

```rust
books::table
    .into_boxed()
    .filter(books::owner_id.eq(auth.id))
    .filter(filter)
    .order_with(&params.sort, params.desc)
```

`into_boxed()` makes the query one type, whatever its order, which `order_with` needs to choose the order at runtime.

`order_with` sorts one table's query. For a list that shows a column from another table, like each book's author, sort and page the books, then load the authors of that page in one query with `eq_any`; see [Associations]({{ '/guides/associations.html' | relative_url }}).

## Paginating

Count the matching rows, then let `Pagination` work out the page:

```rust
let total: i64 = books::table
    .filter(books::owner_id.eq(auth.id))
    .filter(filter.clone())
    .count()
    .get_result(&mut *conn)?;
let pagination = Pagination::new(params.page, total, 25);

let books = books::table
    .into_boxed()
    .filter(books::owner_id.eq(auth.id))
    .filter(filter)
    .order_with(&params.sort, params.desc)
    .offset(pagination.offset())
    .limit(pagination.per_page)
    .load::<Book>(&mut *conn)?;
auth.permits(&books)?;

Ok(templates.html("books/index.html", json!({
    "books": books,
    "search": params.search,
    "sort": params.sort,
    "desc": params.desc,
    "pagination": pagination,
})))
```

`Pagination::new` keeps the page between the first and the last, so `?page=999` shows the last page instead of an empty one. Pass it to the template, and include the `pagination.html` partial that `websnob new` creates to show the page links. The links keep the page's other parameters, so paging through search results keeps the search and the sort.

## Large Tables

On a table with millions of rows, the queries above need care.

### Index What You Filter and Sort By

A query that filters or sorts by a column without an index reads the whole table. Add an index that matches the query, in the same column order:

```sql
-- migrate:up transaction:false
CREATE INDEX CONCURRENTLY loans_created_at_id_idx ON loans (created_at DESC, id DESC);
```

See [Migrations]({{ '/guides/migrations.html' | relative_url }}) for why large tables need `CONCURRENTLY`.

Put columns compared with `=` first, then the one compared as a range or sorted by. When a query only ever looks at some rows, a partial index is smaller and faster:

```sql
CREATE INDEX CONCURRENTLY loans_open_idx ON loans (library_id) WHERE returned_at IS NULL;
```

### Don't Count Everything

`count()` reads every matching row, and on a large table that can take longer than the database's 20-second statement timeout. Skip the total: fetch one row more than a page, and use the extra row only to know whether there is a next page:

```rust
const PER_PAGE: i64 = 30;

let page = params.page.max(1);
let mut loans = loans::table
    .filter(filter)
    .order((loans::created_at.desc(), loans::id.desc()))
    .offset((page - 1) * PER_PAGE)
    .limit(PER_PAGE + 1)
    .load::<Loan>(&mut *conn)?;

let has_next = loans.len() as i64 > PER_PAGE;
loans.truncate(PER_PAGE as usize);
```

Show "Previous" and "Next" links instead of page numbers. Order by a unique column last, like `id`, so rows with the same `created_at` always come in the same order and no row appears on two pages.

An offset still makes PostgreSQL read every row before the page, so page 10,000 is slow. To page through a very large table, filter from the last row of the previous page instead, with `WHERE (created_at, id) < (…, …)`, which an index can jump straight to.

### Search With Care

`ilike '%dune%'` can't use an ordinary index, because the match can start anywhere. On a large table, search by a prefix (`ilike 'dune%'`), by an exact value, or add a trigram index with PostgreSQL's `pg_trgm` extension.

### Check the Plan

To see how PostgreSQL runs a query, run it with `EXPLAIN ANALYZE` in `psql`. A `Seq Scan` on a large table means it's reading every row, and usually that an index is missing.

```sql
EXPLAIN ANALYZE SELECT * FROM loans ORDER BY created_at DESC, id DESC LIMIT 31;
```

## Testing Queries

Create records that should and shouldn't match, and check which ones the page shows:

```rust
#[tokio::test]
async fn test_index_search() {
    let mut app = TestApp::new().await;
    NewBook { title: "Dune".into(), ..Default::default() }.create(&mut app.conn()).unwrap();
    NewBook { title: "Emma".into(), ..Default::default() }.create(&mut app.conn()).unwrap();

    app.login("user").get("/books?search=du").await;

    assert!(app.has_text("Dune"));
    assert!(!app.has_text("Emma"));
}
```

To test sorting, find where each title appears in `app.text()`, and compare the positions.
