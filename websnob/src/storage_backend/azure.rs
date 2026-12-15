use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use chrono::Utc;
use hmac::{Hmac, Mac};
use sha2::Sha256;

use super::{StorageBackend, StorageError, UploadUrl};

type HmacSha256 = Hmac<Sha256>;

pub struct AzureBlobStorage {
    pub account_name: String,
    pub account_key: String, // base64-encoded
    pub container_name: String,
}

impl AzureBlobStorage {
    /// Azure storage configured by the `AZURE_STORAGE_ACCOUNT`, `AZURE_STORAGE_KEY` and `AZURE_STORAGE_CONTAINER` secrets.
    pub fn from_secrets() -> Self {
        Self::new(
            crate::secrets::get("AZURE_STORAGE_ACCOUNT"),
            crate::secrets::get("AZURE_STORAGE_KEY"),
            crate::secrets::get("AZURE_STORAGE_CONTAINER"),
        )
    }

    pub fn new(account_name: String, account_key: String, container_name: String) -> Self {
        Self {
            account_name,
            account_key,
            container_name,
        }
    }

    fn sign_sas(&self, string_to_sign: &str) -> Result<String, StorageError> {
        let key_bytes = BASE64
            .decode(&self.account_key)
            .map_err(|e| StorageError(format!("invalid key: {}", e)))?;
        let mut mac = HmacSha256::new_from_slice(&key_bytes)
            .map_err(|e| StorageError(format!("hmac error: {}", e)))?;
        mac.update(string_to_sign.as_bytes());
        let signature = BASE64.encode(mac.finalize().into_bytes());
        Ok(signature)
    }

    fn generate_sas_token(
        &self,
        blob_name: &str,
        permissions: &str,
        rscd: &str,
    ) -> Result<String, StorageError> {
        let start = Utc::now() - chrono::Duration::minutes(5);
        let expiry = Utc::now() + chrono::Duration::hours(1);

        let st = start.format("%Y-%m-%dT%H:%M:%SZ").to_string();
        let se = expiry.format("%Y-%m-%dT%H:%M:%SZ").to_string();
        let sp = permissions;
        let sr = "b"; // blob
        let sv = "2022-11-02";
        let canonicalized_resource = format!(
            "/blob/{}/{}/{}",
            self.account_name, self.container_name, blob_name
        );

        // StringToSign for blob SAS:
        // sp + \n + st + \n + se + \n + canonicalizedResource + \n +
        // signedIdentifier + \n + signedIP + \n + signedProtocol + \n +
        // signedVersion + \n + signedResource + \n + signedSnapshotTime + \n +
        // signedEncryptionScope + \n + rscc + \n + rscd + \n + rsce + \n + rscl + \n + rsct
        let string_to_sign = format!(
            "{}\n{}\n{}\n{}\n\n\nhttps\n{}\n{}\n\n\n\n{}\n\n\n",
            sp, st, se, canonicalized_resource, sv, sr, rscd
        );

        let sig = self.sign_sas(&string_to_sign)?;

        let mut builder = form_urlencoded::Serializer::new(String::new());
        builder
            .append_pair("sv", sv)
            .append_pair("sr", sr)
            .append_pair("sp", sp)
            .append_pair("st", &st)
            .append_pair("se", &se)
            .append_pair("spr", "https")
            .append_pair("sig", &sig);
        if !rscd.is_empty() {
            builder.append_pair("rscd", rscd);
        }

        Ok(builder.finish())
    }
}

impl StorageBackend for AzureBlobStorage {
    fn generate_upload_url(&self, blob_name: &str) -> Result<UploadUrl, StorageError> {
        let sas = self.generate_sas_token(blob_name, "cw", "")?; // create + write
        let url = format!(
            "https://{}.blob.core.windows.net/{}/{}?{}",
            self.account_name, self.container_name, blob_name, sas
        );
        Ok(UploadUrl {
            url,
            blob_name: blob_name.to_string(),
        })
    }

    fn generate_download_url(&self, blob_name: &str) -> Result<String, StorageError> {
        let sas = self.generate_sas_token(blob_name, "r", "attachment")?; // read, force download
        Ok(format!(
            "https://{}.blob.core.windows.net/{}/{}?{}",
            self.account_name, self.container_name, blob_name, sas
        ))
    }
}
