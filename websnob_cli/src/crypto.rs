//! AES-256-GCM encryption for the secrets file.
//!
//! The ciphertext is stored as `base64(nonce)--base64(ciphertext)` rather than raw bytes
//! so that `secrets.encrypted` stays a text file: git can store it, diff it and show it in
//! a PR without binary-file warnings.

use aes_gcm::aead::{Aead, AeadCore, KeyInit, OsRng};
use aes_gcm::{Aes256Gcm, Key, Nonce};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;

use crate::Result;

const SEPARATOR: &str = "--";

pub fn encrypt(plaintext: &str, key: &[u8; 32]) -> Result<String> {
    let cipher = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(key));
    let nonce = Aes256Gcm::generate_nonce(&mut OsRng);
    let ciphertext = cipher
        .encrypt(&nonce, plaintext.as_bytes())
        .map_err(|_| "failed to encrypt secrets")?;

    Ok(format!(
        "{}{SEPARATOR}{}",
        BASE64.encode(nonce),
        BASE64.encode(ciphertext)
    ))
}

pub fn decrypt(encrypted: &str, key: &[u8; 32]) -> Result<String> {
    let (nonce, ciphertext) = encrypted
        .trim()
        .split_once(SEPARATOR)
        .ok_or("malformed secrets file: expected `base64(nonce)--base64(ciphertext)`")?;

    let nonce = BASE64
        .decode(nonce)
        .map_err(|e| format!("malformed secrets file: bad nonce ({e})"))?;
    let ciphertext = BASE64
        .decode(ciphertext)
        .map_err(|e| format!("malformed secrets file: bad ciphertext ({e})"))?;

    let cipher = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(key));
    let plaintext = cipher
        .decrypt(Nonce::from_slice(&nonce), ciphertext.as_ref())
        .map_err(
            |_| "failed to decrypt secrets: wrong MASTER_KEY, or the file has been tampered with",
        )?;

    Ok(String::from_utf8(plaintext)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: [u8; 32] = [7; 32];

    #[test]
    fn round_trips() {
        let encrypted = encrypt("DOMAIN = \"localhost\"\n", &KEY).unwrap();
        assert_eq!(
            decrypt(&encrypted, &KEY).unwrap(),
            "DOMAIN = \"localhost\"\n"
        );
    }

    #[test]
    fn ciphertext_does_not_leak_the_plaintext() {
        let encrypted = encrypt("PASSWORD = \"hunter2\"", &KEY).unwrap();
        assert!(!encrypted.contains("hunter2"));
        assert!(!encrypted.contains("PASSWORD"));
    }

    #[test]
    fn a_fresh_nonce_is_used_per_encryption() {
        let a = encrypt("same", &KEY).unwrap();
        let b = encrypt("same", &KEY).unwrap();
        assert_ne!(
            a, b,
            "identical plaintext must not produce identical ciphertext"
        );
    }

    #[test]
    fn the_wrong_key_fails_rather_than_returning_garbage() {
        let encrypted = encrypt("DOMAIN = \"localhost\"", &KEY).unwrap();
        let error = decrypt(&encrypted, &[9; 32]).unwrap_err().to_string();
        assert!(
            error.contains("wrong MASTER_KEY"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn tampering_is_detected() {
        let encrypted = encrypt("DOMAIN = \"localhost\"", &KEY).unwrap();
        let (nonce, ciphertext) = encrypted.split_once(SEPARATOR).unwrap();
        let mut bytes = BASE64.decode(ciphertext).unwrap();
        bytes[0] ^= 0xff;
        let tampered = format!("{nonce}{SEPARATOR}{}", BASE64.encode(&bytes));
        assert!(decrypt(&tampered, &KEY).is_err());
    }

    #[test]
    fn a_malformed_file_reports_the_expected_shape() {
        let error = decrypt("not-actually-encrypted", &KEY)
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("malformed secrets file"),
            "unexpected error: {error}"
        );
    }
}
