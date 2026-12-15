pub mod azure;

use std::fmt;

#[derive(Debug)]
pub struct StorageError(pub String);

impl fmt::Display for StorageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "StorageError: {}", self.0)
    }
}

impl std::error::Error for StorageError {}

pub struct UploadUrl {
    pub url: String,
    pub blob_name: String,
}

pub trait StorageBackend: Send + Sync {
    fn generate_upload_url(&self, blob_name: &str) -> Result<UploadUrl, StorageError>;
    fn generate_download_url(&self, blob_name: &str) -> Result<String, StorageError>;
}

/// Storage for tests: hands out URLs that look real, and stores nothing.
pub struct TestStorage;

impl StorageBackend for TestStorage {
    fn generate_upload_url(&self, blob_name: &str) -> Result<UploadUrl, StorageError> {
        Ok(UploadUrl {
            url: format!("https://storage.test/uploads/{blob_name}?upload"),
            blob_name: blob_name.to_string(),
        })
    }

    fn generate_download_url(&self, blob_name: &str) -> Result<String, StorageError> {
        Ok(format!("https://storage.test/uploads/{blob_name}?download"))
    }
}
