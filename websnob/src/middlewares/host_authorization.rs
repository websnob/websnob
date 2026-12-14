//! Rejects requests whose Host header doesn't match the expected domain.
//! Prevents DNS rebinding and other host header attacks.

use axum::http::{StatusCode, header};
use axum::middleware::Next;
use axum::response::IntoResponse;

pub fn host_authorization(
    domain: &'static str,
) -> impl Fn(
    axum::extract::Request,
    Next,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = axum::response::Response> + Send>>
+ Clone
+ Send {
    move |req: axum::extract::Request, next: Next| {
        Box::pin(async move {
            if cfg!(debug_assertions) {
                return next.run(req).await;
            }

            let host = req
                .headers()
                .get(header::HOST)
                .and_then(|v| v.to_str().ok())
                .map(|h| h.split(':').next().unwrap_or(h));

            match host {
                Some(h) if h == domain || h.strip_prefix("www.") == Some(domain) => {
                    next.run(req).await
                }
                _ => (StatusCode::FORBIDDEN, "Blocked host").into_response(),
            }
        })
    }
}
