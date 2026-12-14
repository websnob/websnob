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
