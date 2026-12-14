use axum::body::Bytes;
use axum::extract::{FromRequest, Request};
use axum::http::header;
use garde::Validate;
use serde::de::DeserializeOwned;

use crate::error::WebsnobError;

// TODO: Perhaps we don't need form parsing.
// And logging params should be a different middleware?
// And validation should be a separate step after parsing?
pub struct JsonOrForm<T>(pub T);

impl<S, T> FromRequest<S> for JsonOrForm<T>
where
    S: Send + Sync,
    T: DeserializeOwned + Validate<Context = ()> + 'static,
{
    type Rejection = WebsnobError;

    async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
        let content_type = req
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.split(';').next())
            .unwrap_or("")
            .trim()
            .to_owned();

        let bytes = Bytes::from_request(req, state)
            .await
            .map_err(|e| WebsnobError::one(e.to_string()))?;

        let qs_config = serde_qs::Config::new().use_form_encoding(true);

        let value: serde_json::Value = match content_type.as_str() {
            "application/json" => {
                serde_json::from_slice(&bytes).map_err(|e| WebsnobError::one(e.to_string()))?
            }
            "application/x-www-form-urlencoded" => qs_config
                .deserialize_bytes(&bytes)
                .map_err(|e| WebsnobError::one(e.to_string()))?,
            _ => return Err(WebsnobError::one("Unsupported Content-Type")),
        };
        tracing::debug!(value = ?redact(&value), "request parameters");

        // For form bodies, deserialize straight from the bytes with serde_qs so it can coerce
        // form strings into the target types (numbers, dates, enums); going via `Value` above
        // would leave every leaf a string. JSON already carries real types, so use the `Value`.
        let data: T = if content_type == "application/x-www-form-urlencoded" {
            qs_config
                .deserialize_bytes(&bytes)
                .map_err(|e| WebsnobError::one(e.to_string()))?
        } else {
            serde_json::from_value(value).map_err(|e| WebsnobError::one(e.to_string()))?
        };

        data.validate().map_err(WebsnobError::from)?;

        Ok(JsonOrForm(data))
    }
}

pub(crate) fn redact(value: &serde_json::Value) -> serde_json::Value {
    // TODO, make configurable and support nested keys like "database.password"
    // Matched anywhere in a key, so `password_confirmation` and `current_password` are redacted too.
    const SENSITIVE: &[&str] = &["password", "secret", "token"];

    match value {
        serde_json::Value::Object(map) => {
            let redacted = map
                .iter()
                .map(|(k, v)| {
                    if SENSITIVE.iter().any(|sensitive| k.contains(sensitive)) {
                        (k.clone(), serde_json::Value::String("[REDACTED]".into()))
                    } else {
                        (k.clone(), redact(v))
                    }
                })
                .collect();
            serde_json::Value::Object(redacted)
        }
        _ => value.clone(),
    }
}
