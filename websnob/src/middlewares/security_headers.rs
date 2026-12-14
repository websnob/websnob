//! Stops other sites from framing the app (clickjacking) and browsers from guessing a response's content type.

use axum::http::{HeaderName, HeaderValue, header};
use axum::middleware::Next;
use axum::response::Response;

/// Only the app's own pages may frame it: `frame-ancestors` for current browsers, `X-Frame-Options` for older ones.
const HEADERS: [(HeaderName, &str); 3] = [
    (header::CONTENT_SECURITY_POLICY, "frame-ancestors 'self'"),
    (header::X_FRAME_OPTIONS, "SAMEORIGIN"),
    (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
];

pub async fn security_headers(req: axum::extract::Request, next: Next) -> Response {
    let mut response = next.run(req).await;
    for (name, value) in HEADERS {
        // A handler's own value wins, e.g. a stricter Content-Security-Policy.
        response
            .headers_mut()
            .entry(name)
            .or_insert(HeaderValue::from_static(value));
    }
    response
}

#[cfg(test)]
mod tests {
    use axum::Router;
    use axum::body::Body;
    use axum::http::{Request, StatusCode, header};
    use axum::middleware;
    use axum::routing::get;
    use tower::ServiceExt;

    fn headers(path: &str) -> axum::http::HeaderMap {
        let router = Router::new()
            .route("/", get(|| async { "ok" }))
            .route(
                "/own-policy",
                get(|| async {
                    (
                        [(header::CONTENT_SECURITY_POLICY, "default-src 'self'")],
                        "ok",
                    )
                }),
            )
            .route("/missing", get(|| async { StatusCode::NOT_FOUND }))
            .layer(middleware::from_fn(super::security_headers));
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let request = Request::get(path).body(Body::empty()).unwrap();
        runtime
            .block_on(router.oneshot(request))
            .unwrap()
            .headers()
            .clone()
    }

    #[test]
    fn every_response_forbids_framing_by_other_sites() {
        for path in ["/", "/missing"] {
            let headers = headers(path);
            assert_eq!(
                headers[header::CONTENT_SECURITY_POLICY],
                "frame-ancestors 'self'",
                "{path}"
            );
            assert_eq!(headers[header::X_FRAME_OPTIONS], "SAMEORIGIN", "{path}");
            assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff", "{path}");
        }
    }

    #[test]
    fn a_handlers_own_policy_is_kept() {
        let headers = headers("/own-policy");
        assert_eq!(
            headers[header::CONTENT_SECURITY_POLICY],
            "default-src 'self'"
        );
        assert_eq!(headers[header::X_FRAME_OPTIONS], "SAMEORIGIN");
    }
}
