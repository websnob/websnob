//! Enforces HTTPS. Rejects non-SSL requests and sets the Strict-Transport-Security
//! header so browsers remember to use HTTPS for future visits.

use axum::http::{HeaderValue, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

pub async fn ssl(req: axum::extract::Request, next: Next) -> Response {
    if cfg!(debug_assertions) {
        return next.run(req).await;
    }

    // Forbid non-HTTPS requests (check X-Forwarded-Proto for reverse proxy setups).
    let is_ssl = req
        .headers()
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .map(|v| v == "https")
        .unwrap_or(false);

    if !is_ssl {
        return (StatusCode::FORBIDDEN, "SSL required").into_response();
    }

    // Add HSTS header to enforce HTTPS in browsers.
    let mut resp = next.run(req).await;
    resp.headers_mut()
        .entry(header::STRICT_TRANSPORT_SECURITY)
        .or_insert(HeaderValue::from_static(
            "max-age=63072000; includeSubDomains",
        ));

    resp
}
