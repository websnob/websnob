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

Every upload is filed in a folder of its own account, like `libraries/7/books/`, named by the server: the browser picks neither the folder nor, beyond its filename, the name. Upload URLs allow writing one file, and download URLs reading one, and both expire after an hour. A download URL makes the browser download the file rather than display it, so an uploaded HTML file can't run on your domain.

## Records and Attachments

Two tables track the files:

* `file_blobs` holds one row per stored file: its name in storage, original filename, content type and size.
* `file_attachments` links a blob to a record, by the record's type and id and the attachment's name, like `"files"` or `"cover"`.

Any record can have attachments, without a column or table of its own.

## A File Field

Add the upload field to a form with the `_file_upload.html` partial:

```html
{% raw %}<form id="book-form" data-method="PUT" action="/books/{{ book.id }}">
  {% include "components/_file_upload.html" %}
  <button>Update</button>
</form>{% endraw %}
```

Pass the partial an `upload_prefix`, the folder for this form's files, like `"books"`; the server accepts only the folders it lists. The partial is a `fieldset` with `data-file-upload`. Load `websnob-upload.js` in your layout, and it does the rest: when the user picks files, it fetches an upload URL for each, uploads it with a progress bar, and lists it with a link and a remove button.

When the form is submitted, it carries two extra fields:

* `new_file_blobs`: the files uploaded since the page loaded,
* `existing_file_attachment_ids`: the attachments the user kept.

## Saving Attachments

Add the two fields to the form struct:

```rust
#[serde(default, deserialize_with = "websnob::deserialize::json_or_seq")]
#[garde(skip)]
pub new_file_blobs: Vec<NewFileBlob>,

#[serde(default, deserialize_with = "websnob::deserialize::json_or_seq")]
#[garde(skip)]
pub existing_file_attachment_ids: Vec<String>,
```

Then, in the same transaction as the record, sync them:

```rust
conn.transaction(|conn| {
    diesel::update(books::table.find(id)).set(&form.into_update()).execute(conn)?;
    file_attachments::sync("book", id, "files", auth.library_id, &new_file_blobs, &existing_file_attachment_ids, conn)?;
    Ok::<_, AppError>(())
})?;
```

`sync` creates the new attachments and deletes the ones the user removed. Removing a file is part of updating its record, so it's covered by the record's permission check; there's no separate endpoint to secure.

The form names the new files, so a request could name any file in storage. `sync` refuses, with a 422, any new file outside the account's own folder, so a user can't attach, and get a download link for, a file someone else uploaded.

## Reading a File as Text

A small file the server should read, like a CSV to import, doesn't need storage. Give its input `data-file-text`:

```html
<input type="file" name="csv" accept=".csv" data-file-text data-max-bytes="4000000">
```

`websnob.js` reads the file in the browser and sends its contents as an ordinary form field, `csv`, so the handler receives a `String`. A file over `data-max-bytes` isn't sent.

## Testing Uploads

In tests, storage is a stub that hands out fake URLs and stores nothing. The script adds the `new_file_blobs` field, so a test adds it too, by the form's `id`:

```rust
app.login("user")
    .get(&format!("/books/{}/edit", book.id)).await
    .add_input("book-form", "new_file_blobs", r#"[{"blob_name":"libraries/1/books/1-cover.png","original_filename":"cover.png","content_type":"image/png","byte_size":1024}]"#)
    .click_button("Update").await;
```

For a `data-file-text` input, use `attach_file`, which fails the test if the file is over `data-max-bytes`, as the browser would refuse it:

```rust
app.attach_file("csv", "title,author\nDune,Frank Herbert\n");
```
