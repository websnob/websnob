//! Refuses writes a browser sent from another site, which SameSite=Lax cookies alone don't stop:
//! a cross-site form can still sign a visitor in, as someone else, without any cookie.

use axum::extract::Request;
use axum::http::{Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

pub async fn same_origin_writes(req: Request, next: Next) -> Response {
    if matches!(*req.method(), Method::GET | Method::HEAD | Method::OPTIONS) {
        return next.run(req).await;
    }
    if _same_origin_or_none(&req) {
        next.run(req).await
    } else {
        (StatusCode::FORBIDDEN, "Cross-site request blocked").into_response()
    }
}

/// Browsers send Origin on every cross-site write; clients without one aren't browsers acting for a visitor.
fn _same_origin_or_none(req: &Request) -> bool {
    let header = |name| req.headers().get(name).and_then(|v| v.to_str().ok());
    let Some(origin) = header(header::ORIGIN) else {
        return true;
    };
    // Scheme counts: an http page, open to tampering, must not write to the https site.
    let scheme = header(header::HeaderName::from_static("x-forwarded-proto")).unwrap_or("http");
    header(header::HOST).is_some_and(|host| origin == format!("{scheme}://{host}"))
}

#[cfg(test)]
mod tests {
    use axum::Router;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use axum::middleware;
    use axum::routing::post;
    use tower::ServiceExt;

    fn status(origin: Option<&str>) -> StatusCode {
        let router = Router::new()
            .route("/", post(|| async { "ok" }))
            .layer(middleware::from_fn(super::same_origin_writes));
        let mut request = Request::post("/")
            .header("host", "example.com")
            .header("x-forwarded-proto", "https");
        if let Some(origin) = origin {
            request = request.header("origin", origin);
        }
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        runtime
            .block_on(router.oneshot(request.body(Body::empty()).unwrap()))
            .unwrap()
            .status()
    }

    #[test]
    fn test_same_origin_writes_pass() {
        assert_eq!(status(Some("https://example.com")), StatusCode::OK);
    }

    #[test]
    fn test_writes_without_an_origin_pass() {
        assert_eq!(status(None), StatusCode::OK);
    }

    #[test]
    fn test_cross_site_writes_are_refused() {
        assert_eq!(status(Some("https://evil.example")), StatusCode::FORBIDDEN);
        assert_eq!(status(Some("null")), StatusCode::FORBIDDEN);
        assert_eq!(status(Some("http://example.com")), StatusCode::FORBIDDEN);
    }
}
