//! Files uploaded straight from the browser to storage, and attached to any record.
//!
//! An app creates the two tables with [`MIGRATION`], serves [`upload_url`] from a route of its
//! own (where it checks who may upload, and picks their folder), and calls [`sync`] when it
//! saves a record whose form has the `_file_upload.html` partial.

use diesel::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::error::WebsnobError;
use crate::storage_backend::{StorageBackend, StorageError};

/// The migration that creates `file_blobs` and `file_attachments`: copy it into a file of the app's `migrations/`.
pub const MIGRATION: &str = "-- migrate:up
CREATE TABLE file_blobs (
  id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  blob_name TEXT NOT NULL,
  original_filename TEXT NOT NULL,
  content_type TEXT NOT NULL DEFAULT '',
  byte_size BIGINT NOT NULL DEFAULT 0,
  created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE file_attachments (
  id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  file_blob_id BIGINT NOT NULL REFERENCES file_blobs (id) ON DELETE CASCADE,
  attachable_type TEXT NOT NULL,
  attachable_id BIGINT NOT NULL,
  name TEXT NOT NULL DEFAULT 'files',
  created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX file_attachments_attachable_idx ON file_attachments (attachable_type, attachable_id, name);
CREATE INDEX file_attachments_file_blob_id_idx ON file_attachments (file_blob_id);

-- migrate:down
DROP TABLE file_attachments;
DROP TABLE file_blobs;
";

// The columns of the two tables that websnob reads and writes; `MIGRATION` creates them.
diesel::table! {
    file_blobs (id) {
        id -> Int8,
        blob_name -> Text,
        original_filename -> Text,
        content_type -> Text,
        byte_size -> Int8,
    }
}

diesel::table! {
    file_attachments (id) {
        id -> Int8,
        file_blob_id -> Int8,
        attachable_type -> Text,
        attachable_id -> Int8,
        name -> Text,
    }
}

diesel::joinable!(file_attachments -> file_blobs (file_blob_id));
diesel::allow_tables_to_appear_in_same_query!(file_attachments, file_blobs);

/// A file the browser uploaded, as the form's `new_file_blobs` field names it.
#[derive(Insertable, Deserialize, Serialize, Debug, Clone)]
#[diesel(table_name = file_blobs)]
pub struct NewFileBlob {
    pub blob_name: String,
    pub original_filename: String,
    #[serde(default)]
    pub content_type: String,
    #[serde(default)]
    pub byte_size: i64,
}

/// An attached file, with a short-lived link to download it: what the partial lists.
#[derive(Serialize, Debug, PartialEq, Eq)]
pub struct Attachment {
    pub id: i64,
    pub original_filename: String,
    pub content_type: String,
    pub byte_size: i64,
    pub blob_name: String,
    pub download_url: String,
}

#[derive(Insertable)]
#[diesel(table_name = file_attachments)]
struct NewFileAttachment<'a> {
    file_blob_id: i64,
    attachable_type: &'a str,
    attachable_id: i64,
    name: &'a str,
}

/// An upload URL for one file, filed as `<folder><prefix>/<random>-<filename>`, answered as
/// the JSON `websnob-upload.js` expects. `folder` is the uploader's own, like `"users/7/"`;
/// `prefix` comes from the form, and must be one of `allowed_prefixes`.
pub fn upload_url(
    storage: &dyn StorageBackend,
    folder: &str,
    prefix: &str,
    allowed_prefixes: &[&str],
    filename: &str,
) -> Result<serde_json::Value, WebsnobError> {
    if !allowed_prefixes.contains(&prefix) {
        return Err(WebsnobError::one(format!(
            "Unknown upload folder {prefix:?}"
        )));
    }
    // A slash in the name would file the blob in a folder of the user's choosing.
    let filename = filename.replace(['/', '\\'], "_");
    let random = &crate::auth::generate_token()[..16];
    let blob_name = format!("{folder}{prefix}/{random}-{filename}");
    let upload = storage
        .generate_upload_url(&blob_name)
        .map_err(storage_error)?;
    let download_url = storage
        .generate_download_url(&upload.blob_name)
        .map_err(storage_error)?;
    Ok(json!({
        "upload_url": upload.url,
        "blob_name": upload.blob_name,
        "download_url": download_url,
    }))
}

/// Makes a record's `name` attachments match the form: deletes those not in
/// `existing_attachment_ids`, and attaches `new_file_blobs`. Refuses (422) a new blob outside
/// `folder`: the form names it, so a request could name a file someone else uploaded.
/// Call it in the transaction that saves the record.
pub fn sync<E>(
    conn: &mut PgConnection,
    folder: &str,
    attachable_type: &str,
    attachable_id: i64,
    name: &str,
    new_file_blobs: &[NewFileBlob],
    existing_attachment_ids: &[String],
) -> Result<(), E>
where
    E: From<WebsnobError> + From<diesel::result::Error>,
{
    if let Some(blob) = new_file_blobs
        .iter()
        .find(|b| !b.blob_name.starts_with(folder) || b.blob_name.contains(".."))
    {
        return Err(WebsnobError::one(format!(
            "{} wasn't uploaded by you",
            blob.original_filename
        ))
        .into());
    }

    let keep_ids: Vec<i64> = existing_attachment_ids
        .iter()
        .filter_map(|id| id.parse().ok())
        .collect();
    let removed_blob_ids: Vec<i64> = file_attachments::table
        .filter(file_attachments::attachable_type.eq(attachable_type))
        .filter(file_attachments::attachable_id.eq(attachable_id))
        .filter(file_attachments::name.eq(name))
        .filter(diesel::dsl::not(file_attachments::id.eq_any(&keep_ids)))
        .select(file_attachments::file_blob_id)
        .load(conn)?;
    // Deleting a blob deletes its attachment too, by the foreign key's ON DELETE CASCADE.
    diesel::delete(file_blobs::table.filter(file_blobs::id.eq_any(&removed_blob_ids)))
        .execute(conn)?;

    for blob in new_file_blobs {
        let file_blob_id = diesel::insert_into(file_blobs::table)
            .values(blob)
            .returning(file_blobs::id)
            .get_result::<i64>(conn)?;
        diesel::insert_into(file_attachments::table)
            .values(&NewFileAttachment {
                file_blob_id,
                attachable_type,
                attachable_id,
                name,
            })
            .execute(conn)?;
    }
    Ok(())
}

/// A record's `name` attachments, oldest first, each with a download link: pass them to the
/// template as `file_attachments` for the partial to list.
pub fn load<E>(
    conn: &mut PgConnection,
    storage: &dyn StorageBackend,
    attachable_type: &str,
    attachable_id: i64,
    name: &str,
) -> Result<Vec<Attachment>, E>
where
    E: From<WebsnobError> + From<diesel::result::Error>,
{
    let rows = file_attachments::table
        .inner_join(file_blobs::table)
        .filter(file_attachments::attachable_type.eq(attachable_type))
        .filter(file_attachments::attachable_id.eq(attachable_id))
        .filter(file_attachments::name.eq(name))
        .order(file_attachments::id)
        .select((
            file_attachments::id,
            file_blobs::original_filename,
            file_blobs::content_type,
            file_blobs::byte_size,
            file_blobs::blob_name,
        ))
        .load::<(i64, String, String, i64, String)>(conn)?;
    rows.into_iter()
        .map(
            |(id, original_filename, content_type, byte_size, blob_name)| {
                let download_url = storage
                    .generate_download_url(&blob_name)
                    .map_err(storage_error)?;
                Ok(Attachment {
                    id,
                    original_filename,
                    content_type,
                    byte_size,
                    blob_name,
                    download_url,
                })
            },
        )
        .collect()
}

fn storage_error(e: StorageError) -> WebsnobError {
    WebsnobError::Internal {
        msg: e.to_string(),
        hint: None,
        backtrace: std::backtrace::Backtrace::capture(),
    }
}

#[cfg(test)]
mod tests {
    use diesel::connection::SimpleConnection;
    use diesel::prelude::*;

    use super::*;
    use crate::storage_backend::TestStorage;

    fn _with_tables(test: impl FnOnce(&mut PgConnection)) {
        crate::secrets::set_env(crate::secrets::Env::Test);
        let database = crate::db::database();
        crate::db::find_or_create_database(&database);
        let url = database.connection_string();
        let mut conn = PgConnection::establish(&url).unwrap();
        conn.test_transaction::<_, diesel::result::Error, _>(|conn| {
            let up = MIGRATION.split("-- migrate:down").next().unwrap();
            // Temporary tables, so the test leaves nothing behind and never meets an app's.
            conn.batch_execute(&up.replace("CREATE TABLE", "CREATE TEMP TABLE"))
                .unwrap();
            test(conn);
            Ok(())
        });
    }

    fn _blob(blob_name: &str) -> NewFileBlob {
        NewFileBlob {
            blob_name: blob_name.into(),
            original_filename: "cover.png".into(),
            content_type: "image/png".into(),
            byte_size: 1024,
        }
    }

    fn _sync(
        conn: &mut PgConnection,
        new: &[NewFileBlob],
        keep: &[i64],
    ) -> Result<(), WebsnobError> {
        let keep: Vec<String> = keep.iter().map(i64::to_string).collect();
        sync::<WebsnobError>(conn, "users/1/", "Item", 7, "files", new, &keep)
    }

    impl From<diesel::result::Error> for WebsnobError {
        fn from(e: diesel::result::Error) -> Self {
            WebsnobError::one(e.to_string())
        }
    }

    #[test]
    fn test_upload_url_files_the_upload_in_the_folder() {
        let json = upload_url(
            &TestStorage,
            "users/1/",
            "items",
            &["items"],
            "../../a/b.pdf",
        )
        .unwrap();
        let blob_name = json["blob_name"].as_str().unwrap();
        let name = blob_name.strip_prefix("users/1/items/").expect(blob_name);
        assert!(!name.contains('/'), "{blob_name}");
        assert!(name.ends_with("-.._.._a_b.pdf"), "{blob_name}");
        assert!(json["upload_url"].as_str().unwrap().contains(blob_name));
        assert!(json["download_url"].as_str().unwrap().contains(blob_name));
    }

    #[test]
    fn test_upload_url_refuses_an_unknown_prefix() {
        for prefix in ["invoices", "../items", "users/2"] {
            assert!(
                upload_url(&TestStorage, "users/1/", prefix, &["items"], "a.pdf").is_err(),
                "{prefix}"
            );
        }
    }

    #[test]
    fn test_sync_attaches_loads_and_removes() {
        _with_tables(|conn| {
            _sync(
                conn,
                &[
                    _blob("users/1/items/a-cover.png"),
                    _blob("users/1/items/b-cover.png"),
                ],
                &[],
            )
            .unwrap();
            let attached = load::<WebsnobError>(conn, &TestStorage, "Item", 7, "files").unwrap();
            assert_eq!(attached.len(), 2);
            assert!(
                attached[0]
                    .download_url
                    .contains("users/1/items/a-cover.png")
            );

            _sync(conn, &[], &[attached[1].id]).unwrap();
            let attached_after =
                load::<WebsnobError>(conn, &TestStorage, "Item", 7, "files").unwrap();
            assert_eq!(attached_after, vec![attached.into_iter().nth(1).unwrap()]);
            let blobs: i64 = file_blobs::table.count().get_result(conn).unwrap();
            assert_eq!(blobs, 1, "the removed file's blob is deleted too");
        });
    }

    #[test]
    fn test_sync_refuses_a_file_from_another_folder() {
        _with_tables(|conn| {
            for blob_name in ["users/2/items/a.png", "users/1/../2/items/a.png"] {
                let result = _sync(conn, &[_blob(blob_name)], &[]);
                assert!(result.is_err(), "{blob_name}");
            }
            let blobs: i64 = file_blobs::table.count().get_result(conn).unwrap();
            assert_eq!(blobs, 0);
        });
    }
}
