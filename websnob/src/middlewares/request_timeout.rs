use std::time::Duration;

use axum::extract::{MatchedPath, Request, State};
use axum::http::StatusCode;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

/// Ends a request that takes longer than `timeout` with a 503, and reports it as an error grouped
/// by route, so the endpoints that time out show up as issues rather than only as slow
/// transactions.
///
/// Not a 408, which says the client was too slow to send its request: browsers and proxies may
/// resend a request answered with one, which would run a write twice, as the handler is still running.
///
/// The handler itself keeps running on the blocking pool (it cannot be cancelled), so its queries
/// are bounded by the pooled connections' `statement_timeout` instead (see `db`).
pub async fn request_timeout(
    State(timeout): State<Duration>,
    request: Request,
    next: Next,
) -> Response {
    let method = request.method().clone();
    // The route, not the path, so `/areas/1` and `/areas/2` are one issue.
    let route = request
        .extensions()
        .get::<MatchedPath>()
        .map_or("<unmatched>".to_owned(), |path| path.as_str().to_owned());

    match tokio::time::timeout(timeout, next.run(request)).await {
        Ok(response) => response,
        Err(_) => {
            tracing::error!(?timeout, "Request timed out: {method} {route}");
            StatusCode::SERVICE_UNAVAILABLE.into_response()
        }
    }
}
