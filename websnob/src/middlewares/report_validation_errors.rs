use axum::body::Body;
use axum::extract::{OriginalUri, Request};
use axum::http::StatusCode;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use http_body_util::BodyExt;

use crate::monitoring_backend;

/// Matches axum's `DefaultBodyLimit`, so buffering the body below cannot let through a request the
/// extractor would otherwise have rejected as too large.
const MAX_BODY_BYTES: usize = 2 * 1024 * 1024;

/// Monitoring services truncate oversized values anyway, and the first few KB of a body already
/// show the shape of the problem.
const MAX_REPORTED_BYTES: usize = 4096;

/// Reports rejected request bodies (HTTP 422) to monitoring, so a client sending us garbage is visible
/// instead of only showing up in that client's own 422.
///
/// Validation failures are raised in several places — body parsing and `garde` checks in the
/// `JsonOrForm` extractor, explicit checks inside handlers, and the constraint mappings passed to
/// `WebsnobError::from_diesel` — so this reads the finished response rather than hooking every site.
pub async fn report_validation_errors(request: Request<Body>, next: Next) -> Response {
    let method = request.method().clone();
    // Nesting strips the prefix from the request URI, so a middleware layered inside a nested
    // router sees only the inner path, which may collide with a same-named route mounted
    // elsewhere. `OriginalUri` is the path the client actually called.
    let path = request
        .extensions()
        .get::<OriginalUri>()
        .map(|uri| uri.path().to_owned())
        .unwrap_or_else(|| request.uri().path().to_owned());

    // Buffer the request body so a rejection can report what was actually sent. `Bytes` is
    // reference counted and the extractor collects the body anyway, so passing the buffer on
    // costs an extra pointer rather than an extra copy.
    let (parts, body) = request.into_parts();
    let Ok(body) = axum::body::to_bytes(body, MAX_BODY_BYTES).await else {
        return StatusCode::PAYLOAD_TOO_LARGE.into_response();
    };
    let response = next
        .run(Request::from_parts(parts, Body::from(body.clone())))
        .await;

    if response.status() != StatusCode::UNPROCESSABLE_ENTITY {
        return response;
    }

    // The response body is the `{"errors": [...]}` payload we are about to return, so it already
    // names the fields and messages that failed.
    let (parts, errors) = response.into_parts();
    let errors = errors.collect().await.unwrap().to_bytes();

    // The body is attached as data rather than put into the message, which would give every
    // request its own issue once the ids in it differ. It is structured JSON where possible, so
    // data scrubbing redacts only the offending fields rather than the whole body.
    let sent: serde_json::Value = if body.len() > MAX_REPORTED_BYTES {
        let head = String::from_utf8_lossy(&body[..MAX_REPORTED_BYTES]);
        format!("{head}… [truncated]").into()
    } else {
        serde_json::from_slice(&body)
            .unwrap_or_else(|_| String::from_utf8_lossy(&body).into_owned().into())
    };
    let rejected = String::from_utf8_lossy(&errors);
    monitoring_backend::report_warning(
        &format!("{method} {path} rejected: {rejected}"),
        &[("request.body", sent)],
    );

    Response::from_parts(parts, Body::from(errors))
}
