---
layout: guide
title: File Uploads and Storage
description: Upload files straight from the browser to cloud storage, and attach them to records.
---

<div class="intro" markdown="1">
After reading this guide, you will know:

* Why files go from the browser straight to storage.
* How to add a file field to a form.
* How uploaded files are attached to a record, and removed again.
* How to read a small file as text instead.
* How to test uploads.
</div>

* TOC
{:toc}

## Straight to Storage

Files don't pass through your server. The browser asks your app for a short-lived upload URL, sends the file straight to cloud storage, and then submits the form with the file's name in storage. Your server never holds a large upload in memory, and a slow upload doesn't tie up a request.

Websnob stores files in Azure Blob Storage. Configure it with three [secrets]({{ '/guides/secrets.html' | relative_url }}):

```toml
AZURE_STORAGE_ACCOUNT = "blogfiles"
AZURE_STORAGE_KEY = "…"
AZURE_STORAGE_CONTAINER = "uploads"
```

Upload URLs allow writing one file, and download URLs reading one, and both expire after an hour. A download URL makes the browser download the file rather than display it, so an uploaded HTML file can't run on your domain.

## Setting Up

Uploads take four pieces. A new app has none of them switched on, so an app without uploads needs no storage account.

**The storage**, in the app's state, so handlers can ask for it. Add a field to `AppState` in `blog/src/app_state.rs`, and build it from the secrets in `new`:

```rust
use std::sync::Arc;
use websnob::storage_backend::StorageBackend;
use websnob::storage_backend::azure::AzureBlobStorage;

#[derive(Clone, FromRef)]
pub struct AppState {
    pub conn: ConnSource,
    pub templates: Templates,
    pub storage: Arc<dyn StorageBackend>,
}

// in `impl WebsnobState for AppState`
fn new(conn: ConnSource, templates: Templates) -> Self {
    AppState { conn, templates, storage: Arc::new(AzureBlobStorage::from_secrets()) }
}
```

`AppState::new` reads the three secrets, so add them, with `websnob secrets edit`, to every environment the server runs in, development included. Tests use `TestStorage` instead, which hands out fake URLs and stores nothing. Override `router()` in `impl TestConfigTrait for TestConfig`, in `blog/src/test_config.rs`:

```rust
use std::sync::{Arc, Mutex};

use axum::Router;
use websnob::db::ConnSource;

use crate::templates::Templates;

// in `impl TestConfigTrait for TestConfig`
fn router() -> Router {
    let state = AppState {
        conn: ConnSource::Slot(Arc::new(Mutex::new(None))),
        templates: Templates::load_embedded(&crate::APP),
        storage: Arc::new(websnob::storage_backend::TestStorage),
    };
    crate::router::router(state, "localhost")
}
```

**The tables.** Two tables track the files:

* `file_blobs` holds one row per stored file: its name in storage, original filename, content type and size.
* `file_attachments` links a blob to a record, by the record's type and id and the attachment's name, like `"files"` or `"cover"`.

Any record can have attachments, without a column or table of its own. Create a migration, and paste in the SQL from [`websnob::file_attachments::MIGRATION`](https://docs.rs/websnob/latest/websnob/file_attachments/constant.MIGRATION.html):

```bash
$ websnob secrets exec dev -- dbmate new create_file_attachments
```

**The upload URL route.** Every upload is filed in a folder of its own account, like `users/7/books/`, named by the server: the browser picks neither the folder nor, beyond its filename, the name. Your app decides who may upload and which folder is theirs, in a handler like this one, in `blog/src/handlers/file_attachments.rs`:

```rust
use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::response::IntoResponse;
use serde::Deserialize;
use websnob::auth::Auth;
use websnob::storage_backend::StorageBackend;

use crate::app_error::AppError;
use crate::models::User;
use crate::permissions::FileUpload;

/// The folders a form may upload into, within the user's own folder.
const UPLOAD_PREFIXES: &[&str] = &["books"];

#[derive(Deserialize)]
pub struct UploadUrlParams {
    filename: String,
    prefix: String,
}

pub fn upload_url(
    State(storage): State<Arc<dyn StorageBackend>>,
    auth: Auth<User>,
    Json(params): Json<UploadUrlParams>,
) -> Result<impl IntoResponse, AppError> {
    auth.permit_verb(&FileUpload, Verb::Create)?;
    let folder = format!("users/{}/", auth.id);
    let json = websnob::file_attachments::upload_url(&*storage, &folder, &params.prefix, UPLOAD_PREFIXES, &params.filename)?;
    Ok(Json(json))
}
```

Route it, among the signed-in routes:

```rust
.route("/file-attachments/upload-url", websnob::spawn_blocking::post(file_attachments::upload_url))
```

The signed-in routes are behind `ensure_permissions_checked`, so the handler checks a rule, like any other. Its route isn't a resource's, so it gives the verb. Asking for an upload URL has no record of its own, so give it a marker type and an arm in `blog_models/src/permissions.rs`:

```rust
/// Asking for an upload URL: anyone signed in may upload into their own folder, and attaching the file is checked with its record.
pub struct FileUpload;

// in `permit_model!`
FileUpload(_) => [Create],
```

See [Permissions]({{ '/guides/permissions.html' | relative_url }}).

**The script.** Load `websnob-upload.js` in the layout's `<head>`, next to `websnob.js`. Websnob serves it, so there's nothing to copy:

```html
{% raw %}<script src="/static{{ git_hash_suffix }}/websnob-upload.js" defer></script>{% endraw %}
```

## A File Field

Add the upload field to a form with the `components/_file_upload.html` partial, which `websnob new` puts in every app. Set `upload_prefix`, the folder for this form's files, before including it:

```html
{% raw %}<form id="book-form" data-method="PUT" action="/books/{{ book.id }}">
  {% set upload_prefix = "books" %}
  {% include "components/_file_upload.html" %}
  <button>Update</button>
</form>{% endraw %}
```

The partial is a `fieldset` with `data-file-upload`, and `websnob-upload.js` does the rest: when the user picks files, it asks `/file-attachments/upload-url` for an upload URL for each, uploads it with a progress bar, and lists it with a link and a remove button. If your route has another path, set `upload_url` too.

The partial lists the record's files from a `file_attachments` variable. The edit handler takes the storage, `State(storage): State<Arc<dyn StorageBackend>>`, and loads them:

```rust
let file_attachments = websnob::file_attachments::load::<AppError>(&mut conn, &*storage, "Book", book.id, "files")?;
Ok(templates.html("books/edit.html", json!({ "book": book, "file_attachments": file_attachments })))
```

When the form is submitted, it carries two extra fields:

* `new_file_blobs`: the files uploaded since the page loaded,
* `existing_file_attachment_ids`: the attachments the user kept.

## Saving Attachments

Add the two fields to the form struct:

```rust
use websnob::file_attachments::NewFileBlob;

#[serde(default, deserialize_with = "websnob::deserialize::json_or_seq")]
#[garde(skip)]
pub new_file_blobs: Vec<NewFileBlob>,

#[serde(default, deserialize_with = "websnob::deserialize::json_or_seq")]
#[garde(skip)]
pub existing_file_attachment_ids: Vec<String>,
```

Then, in the same transaction as the record, sync them:

```rust
let folder = format!("users/{}/", auth.id);
conn.transaction(|conn| {
    diesel::update(books::table.find(id)).set(books::title.eq(&form.title)).execute(conn)?;
    websnob::file_attachments::sync::<AppError>(
        conn, &folder, "Book", id, "files", &form.new_file_blobs, &form.existing_file_attachment_ids,
    )?;
    Ok::<_, AppError>(())
})?;
```

When the update also saves the rest of the form with `into_update`, which takes the form by value, take the two lists out of it first, with `std::mem::take(&mut form.new_file_blobs)`.

`sync` creates the new attachments and deletes the ones the user removed. Removing a file is part of updating its record, so it's covered by the record's permission check; there's no separate endpoint to secure.

The form names the new files, so a request could name any file in storage. `sync` refuses, with a 422, any new file outside the folder you pass it, so a user can't attach, and get a download link for, a file someone else uploaded.

## Reading a File as Text

A small file the server should read, like a CSV to import, doesn't need storage. Give its input `data-file-text`:

```html
<input type="file" name="csv" accept=".csv" data-file-text data-max-bytes="4000000">
```

`websnob.js` reads the file in the browser and sends its contents as an ordinary form field, `csv`, so the handler receives a `String`. A file over `data-max-bytes` isn't sent.

## Testing Uploads

In tests, storage is `TestStorage`, so nothing is uploaded. Ask for an upload URL as the script would:

```rust
app.login("user")
    .post("/file-attachments/upload-url", json!({ "filename": "cover.png", "prefix": "books" }).to_string().into())
    .await;
assert_eq!(app.status(), 200);
assert!(app.json()["blob_name"].as_str().unwrap().starts_with(&format!("users/{}/books/", user_id)));
```

The script adds the `new_file_blobs` field to the form, so a test adds it too, by the form's `id`:

{% raw %}
```rust
app.login("user")
    .get(&format!("/books/{}/edit", book.id)).await
    .add_input("book-form", "new_file_blobs", &format!(
        r#"[{{"blob_name":"users/{user_id}/books/1-cover.png","original_filename":"cover.png","content_type":"image/png","byte_size":1024}}]"#
    ))
    .click_button("Update").await;
```
{% endraw %}

Test that a file from another user's folder is refused with a 422, too.

For a `data-file-text` input, use `attach_file`, which fails the test if the file is over `data-max-bytes`, as the browser would refuse it:

```rust
app.attach_file("csv", "title,author\nDune,Frank Herbert\n");
```
