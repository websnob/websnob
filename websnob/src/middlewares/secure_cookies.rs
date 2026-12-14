//! Safety net that appends the Secure flag to any Set-Cookie header missing it.
//! Logs a warning so the offending handler can be fixed at the source.

use axum::http::{HeaderValue, header};
use axum::middleware::Next;
use axum::response::Response;

pub async fn secure_cookies(req: axum::extract::Request, next: Next) -> Response {
    if cfg!(debug_assertions) {
        return next.run(req).await;
    }

    let mut resp = next.run(req).await;

    let cookies: Vec<HeaderValue> = resp
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .map(|v| {
            let s = v.to_str().unwrap_or_default();
            if s.to_ascii_lowercase().contains("; secure") {
                v.clone()
            } else {
                tracing::warn!(cookie = %s, "Set-Cookie missing Secure flag, adding it");
                HeaderValue::from_str(&format!("{s}; Secure")).unwrap_or_else(|_| v.clone())
            }
        })
        .collect();

    if !cookies.is_empty() {
        resp.headers_mut().remove(header::SET_COOKIE);
        for cookie in cookies {
            resp.headers_mut().append(header::SET_COOKIE, cookie);
        }
    }

    resp
}
