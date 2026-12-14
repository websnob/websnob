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

When the data is small, a few thousand rows at most, build the file in the handler and answer with it:

```rust
pub fn export(auth: Auth<Member>, mut conn: DbConn) -> Result<impl IntoResponse, AppError> {
    let loans = Permitted::loans(&auth).load::<Loan>(&mut *conn)?;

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
.route("/trips/exports", post(trip_exports::create))
.route("/trips/exports/{id}", get(trip_exports::show))
.route("/trips/exports/{id}/download", get(trip_exports::download))
```

1. `create` records the export, starts it in the background and answers right away with its id.
2. `show` answers with the export's status, which the page polls.
3. `download` sends the file once it's ready.

The export is a record, so its status survives the request that started it:

```sql
CREATE TABLE trip_exports (
  id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  authority_id BIGINT NOT NULL REFERENCES authorities (id),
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
    auth: Auth<AuthorityAdmin>,
    State(source): State<ConnSource>,
    Query(filters): Query<IndexParams>,
    mut conn: DbConn,
) -> Result<impl IntoResponse, AppError> {
    let export = NewTripExport { authority_id: auth.authority_id, filters: json!(filters) }.create(&mut conn)?;

    let export_id = export.id;
    websnob::db::run_in_background(&source, &mut conn, "trip_export", move |conn| {
        services::trip_export::run_export(conn, export_id, filters);
    });

    Ok(Json(json!({ "id": export.id })))
}
```

The work runs on a thread and a database connection of its own, outside the pool, and is logged and reported like a [scheduled job]({{ '/guides/scheduled-jobs.html' | relative_url }}). Pass it the filters the user had on the page, so the export has the rows the user was looking at.

The service marks the export `processing`, writes the file, then marks it `ready` with the file's path, or `failed` with an error. Catch a panic too, and mark the export failed: otherwise it stays `processing`, and the page waits for it forever.

## Waiting on the Page

`show` answers with the status:

```rust
pub fn show(auth: Auth<AuthorityAdmin>, Path(id): Path<i64>, mut conn: DbConn) -> Result<impl IntoResponse, AppError> {
    let export = Permitted::trip_exports(&auth).filter(trip_exports::id.eq(id)).first::<TripExport>(&mut *conn)?;
    Ok(Json(json!({ "status": export.status.as_str(), "error": export.error })))
}
```

A button with `data-poll` does the rest, with no JavaScript of your own:

```html
<button data-poll="/trips/exports"
        data-poll-start="Starting export…"
        data-poll-progress="Generating export…"
        data-poll-ready="Export ready"
        data-poll-download="Download CSV"
        data-poll-error="Export failed">Export CSV</button>
<span class="poll-status"></span>
```

On a click, `websnob.js` posts to the URL, with the page's query string, so the export gets the page's filters. Then it asks `/trips/exports/{id}` every 2 seconds, and shows its progress in `.poll-status`. While the status is `pending` or `processing` it keeps asking; at `ready` it shows a link to `/trips/exports/{id}/download`; anything else shows the error.

## Writing Millions of Rows

Loading every row before writing the file needs memory for all of them. Read in batches, and write each one as it arrives:

```rust
const BATCH_SIZE: i64 = 10_000;

let mut writer = csv::Writer::from_writer(fs::File::create(&path)?);
let mut cursor: Option<(DateTime<Utc>, Uuid)> = None;
loop {
    let mut query = scope.trips().into_boxed();
    if let Some((last_at, last_uuid)) = cursor {
        query = query.filter(trips::start_datetime.gt(last_at)
            .or(trips::start_datetime.eq(last_at).and(trips::trip_uuid.gt(last_uuid))));
    }
    let rows: Vec<ExportRow> = query
        .order((trips::start_datetime.asc(), trips::trip_uuid.asc()))
        .limit(BATCH_SIZE)
        .load(conn)?;
    let Some(last) = rows.last() else { break };
    cursor = Some((last.start_datetime, last.trip_uuid));
    for row in &rows {
        writer.write_record(row.to_record())?;
    }
}
writer.flush()?;
```

* **Use a cursor, not an offset.** `OFFSET 5000000` makes the database read and skip five million rows for every batch. A cursor starts each batch where the last one ended, using an index on the sort columns. See [Querying]({{ '/guides/querying.html' | relative_url }}).
* **Sort by something unique.** The cursor needs a total order, so end the sort with a unique column, like `trip_uuid`. With only a timestamp, rows that share one could be skipped or written twice.
* **Select only the columns you write.** A struct of its own for the export row keeps large columns, like a route's geometry, out of memory.

## Where the File Goes

A file on the server's disk is the simplest place, and works with one server. It goes when the server is rebuilt, which is fine for an export the user downloads within the hour. Delete old exports with a scheduled job.

With several servers, or files kept for longer, upload the file to storage instead, and let `download` redirect to a short-lived download URL. See [File Uploads and Storage]({{ '/guides/file-uploads.html' | relative_url }}).

`download` checks permissions and the status again, since anyone can type the URL:

```rust
pub fn download(auth: Auth<AuthorityAdmin>, Path(id): Path<i64>, mut conn: DbConn) -> Result<impl IntoResponse, AppError> {
    let export = Permitted::trip_exports(&auth).filter(trip_exports::id.eq(id)).first::<TripExport>(&mut *conn)?;
    if export.status != TripExportStatus::Ready {
        return Err(WebsnobError::NotFound.into());
    }
    let path = export.file_path.ok_or(WebsnobError::NotFound)?;
    let bytes = std::fs::read(&path).map_err(|_| WebsnobError::NotFound)?;
    Ok(([("content-type", "text/csv"), ("content-disposition", "attachment; filename=\"trips.csv\"")], bytes))
}
```

## Testing

In tests, `run_in_background` runs the work right away, on the test's own connection. The export is finished by the time `create` answers, so a test needs no polling:

```rust
#[tokio::test]
async fn test_export() {
    let mut app = TestApp::new().await;
    let authority = test_authority(&mut app);
    NewTrip { authority_uuid: authority.uuid, ..Default::default() }.create(&mut app.conn()).unwrap();

    app.login("authority-admin").post("/trips/exports", Body::empty()).await;
    let id = app.json()["id"].as_i64().unwrap();

    app.get(&format!("/trips/exports/{id}")).await;
    assert_eq!(app.json()["status"], "ready");

    app.get(&format!("/trips/exports/{id}/download")).await;
    assert!(app.text().contains("start_datetime"));
}
```

Also test that an export leaves out what the user may not see, and that a failure marks the export `failed` with its error. To test the batching, lower the batch size in a test-only build, or write a few more rows than one batch holds.
