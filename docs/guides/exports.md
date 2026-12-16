---
layout: guide
title: Exports and Downloads
description: Let users download data, from a small CSV to millions of rows, without holding up a request.
---

<div class="intro" markdown="1">
After reading this guide, you will know:

* How to answer a request with a file to download.
* Why a large export runs in the background, and how the page waits for it.
* How to write millions of rows without loading them all into memory.
* How to test an export.
</div>

* TOC
{:toc}

## A Small Download

When the data is small, a few thousand rows at most, build the file in the handler and answer with it. The examples write CSV with the [csv](https://docs.rs/csv) crate; add it with `cargo add csv -p blog`:

```rust
pub fn export(auth: Auth<Member>, mut conn: DbConn) -> Result<impl IntoResponse, AppError> {
    let loans = loans::table.filter(loans::member_id.eq(auth.id)).load::<Loan>(&mut *conn)?;
    // Its route isn't a resource's, so it gives the verb.
    auth.permits_verb(&loans, Verb::Index)?;

    // Writing to memory can't fail, so there's no error to handle.
    let mut writer = csv::Writer::from_writer(vec![]);
    writer.write_record(["id", "book_id", "borrowed_at"]).unwrap();
    for loan in &loans {
        writer.write_record([loan.id.to_string(), loan.book_id.to_string(), loan.borrowed_at.to_rfc3339()]).unwrap();
    }
    let bytes = writer.into_inner().unwrap();

    Ok(([("content-type", "text/csv"), ("content-disposition", "attachment; filename=\"loans.csv\"")], bytes))
}
```

`content-disposition: attachment` makes the browser save the file instead of showing it. Link to it with `data-no-fetch`, so `websnob.js` leaves the click to the browser:

```html
<a href="/loans/export.csv" data-no-fetch download>Download CSV</a>
```

Check permissions like any other read: an export is a list, and must leave out what the user may not see. See [Permissions]({{ '/guides/permissions.html' | relative_url }}).

## Large Exports Run in the Background

A request is cut off after 30 seconds, and a query after 20. An export of a year of data can take minutes. It would also hold one of the 8 pooled connections for all that time. So a large export takes three routes:

```rust
.route("/loans/exports", post(loan_exports::create))
.route("/loans/exports/{id}", get(loan_exports::show))
.route("/loans/exports/{id}/download", get(loan_exports::download))
```

1. `create` records the export, starts it in the background and answers right away with its id.
2. `show` answers with the export's status, which the page polls.
3. `download` sends the file once it's ready.

The export is a record, so its status survives the request that started it:

```sql
CREATE TABLE loan_exports (
  id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  library_id BIGINT NOT NULL REFERENCES libraries (id),
  filters JSONB NOT NULL,
  status TEXT NOT NULL DEFAULT 'pending',
  file_path TEXT,
  error TEXT,
  created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
  completed_at TIMESTAMPTZ
);
```

## Starting the Export

`create` saves the export, and hands the work to `run_in_background`:

```rust
pub fn create(
    auth: Auth<Librarian>,
    State(source): State<ConnSource>,
    Query(filters): Query<IndexParams>,
    mut conn: DbConn,
) -> Result<impl IntoResponse, AppError> {
    let new_export = NewLoanExport { library_id: auth.library_id, filters: json!(filters) };
    auth.permit_verb(&new_export, Verb::Create)?;
    let export = new_export.create(&mut conn)?;

    let export_id = export.id;
    websnob::db::run_in_background(&source, &mut conn, "loan_export", move |conn| {
        services::loan_export::run_export(conn, export_id, filters);
    });

    Ok(Json(json!({ "id": export.id })))
}
```

The work runs on a thread and a database connection of its own, outside the pool, and is logged and reported like a [scheduled job]({{ '/guides/scheduled-jobs.html' | relative_url }}). Pass it the filters the user had on the page, so the export has the rows the user was looking at.

The service marks the export `processing`, writes the file, then marks it `ready` with the file's path, or `failed` with an error. Catch a panic too, and mark the export failed: otherwise it stays `processing`, and the page waits for it forever.

Work in the background dies with the server, so a deploy or a restart in the middle of an export leaves it `processing` too. Mark exports that have been `processing` for longer than any export takes as `failed`, from a [scheduled job]({{ '/guides/scheduled-jobs.html' | relative_url }}), so the user can start another.

## Waiting on the Page

`show` answers with the status:

```rust
pub fn show(auth: Auth<Librarian>, Path(id): Path<i64>, mut conn: DbConn) -> Result<impl IntoResponse, AppError> {
    let export = loan_exports::table.find(id).first::<LoanExport>(&mut *conn)?;
    auth.permit_verb(&export, Verb::Show)?;
    Ok(Json(json!({ "status": export.status.as_str(), "error": export.error })))
}
```

A button with `data-poll` does the rest, with no JavaScript of your own:

```html
<button data-poll="/loans/exports"
        data-poll-start="Starting export…"
        data-poll-progress="Generating export…"
        data-poll-ready="Export ready"
        data-poll-download="Download CSV"
        data-poll-error="Export failed">Export CSV</button>
<span class="poll-status"></span>
```

On a click, `websnob.js` posts to the URL, with the page's query string, so the export gets the page's filters. Then it asks `/loans/exports/{id}` every 2 seconds, and shows its progress in `.poll-status`. While the status is `pending` or `processing` it keeps asking; at `ready` it shows a link to `/loans/exports/{id}/download`; anything else shows the error.

## Writing Millions of Rows

Loading every row before writing the file needs memory for all of them. Read in batches, and write each one as it arrives:

```rust
const BATCH_SIZE: i64 = 10_000;

let mut writer = csv::Writer::from_writer(fs::File::create(&path)?);
let mut cursor: Option<(DateTime<Utc>, i64)> = None;
loop {
    let mut query = loans::table.filter(loans::library_id.eq(export.library_id)).into_boxed();
    if let Some((last_at, last_id)) = cursor {
        query = query.filter(loans::borrowed_at.gt(last_at)
            .or(loans::borrowed_at.eq(last_at).and(loans::id.gt(last_id))));
    }
    let rows: Vec<ExportRow> = query
        .order((loans::borrowed_at.asc(), loans::id.asc()))
        .limit(BATCH_SIZE)
        .load(conn)?;
    let Some(last) = rows.last() else { break };
    cursor = Some((last.borrowed_at, last.id));
    for row in &rows {
        writer.write_record(row.to_record())?;
    }
}
writer.flush()?;
```

* **Use a cursor, not an offset.** `OFFSET 5000000` makes the database read and skip five million rows for every batch. A cursor starts each batch where the last one ended, using an index on the sort columns. See [Querying]({{ '/guides/querying.html' | relative_url }}).
* **Sort by something unique.** The cursor needs a total order, so end the sort with a unique column, like `id`. With only a timestamp, rows that share one could be skipped or written twice.
* **Select only the columns you write.** A struct of its own for the export row keeps large columns, like a book's full description, out of memory.

## Where the File Goes

A file on the server's disk is the simplest place, and works with one server. It goes when the server is rebuilt, which is fine for an export the user downloads within the hour. Delete old exports with a scheduled job.

With several servers, or files kept for longer, upload the file to storage instead, and let `download` redirect to a short-lived download URL. See [File Uploads and Storage]({{ '/guides/file-uploads.html' | relative_url }}).

`download` checks permissions and the status again, since anyone can type the URL:

```rust
pub fn download(auth: Auth<Librarian>, Path(id): Path<i64>, mut conn: DbConn) -> Result<impl IntoResponse, AppError> {
    let export = loan_exports::table.find(id).first::<LoanExport>(&mut *conn)?;
    auth.permit_verb(&export, Verb::Show)?;
    if export.status != LoanExportStatus::Ready {
        return Err(WebsnobError::NotFound.into());
    }
    let path = export.file_path.ok_or(WebsnobError::NotFound)?;
    let bytes = std::fs::read(&path).map_err(|_| WebsnobError::NotFound)?;
    Ok(([("content-type", "text/csv"), ("content-disposition", "attachment; filename=\"loans.csv\"")], bytes))
}
```

## Testing

In tests, `run_in_background` runs the work right away, on the test's own connection. The export is finished by the time `create` answers, so a test needs no polling:

```rust
#[tokio::test]
async fn test_export() {
    let mut app = TestApp::new().await;
    let library = test_library(&mut app);
    NewLoan { library_id: library.id, ..Default::default() }.create(&mut app.conn()).unwrap();

    app.login("librarian").post("/loans/exports", Body::empty()).await;
    let id = app.json()["id"].as_i64().unwrap();

    app.get(&format!("/loans/exports/{id}")).await;
    assert_eq!(app.json()["status"], "ready");

    app.get(&format!("/loans/exports/{id}/download")).await;
    assert!(app.text().contains("borrowed_at"));
}
```

Also test that an export leaves out what the user may not see, and that a failure marks the export `failed` with its error. To test the batching, lower the batch size in a test-only build, like `const BATCH_SIZE: i64 = if cfg!(test) { 2 } else { 10_000 };`, and write a few more rows than one batch holds.
