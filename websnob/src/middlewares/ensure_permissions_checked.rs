use axum::http::StatusCode;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use serde_json::json;

use crate::permissions::PermissionsChecked;

pub async fn ensure_permissions_checked(req: axum::extract::Request, next: Next) -> Response {
    let response = next.run(req).await;

    // Error responses keep their status; redirects are checked too, as writes answer with a 303.
    if !response.status().is_success() && !response.status().is_redirection() {
        return response;
    }

    // Check if the handler marked permissions as checked (transferred from blocking thread)
    if response.extensions().get::<PermissionsChecked>().is_some() {
        return response;
    }

    (
        StatusCode::FORBIDDEN,
        axum::Json(json!({
            "errors": [{ "message": "Permission check not performed." }]
        })),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use axum::Router;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use axum::middleware;
    use tower::ServiceExt;

    use crate::spawn_blocking::{get, post};

    fn redirect_unchecked() -> (StatusCode, [(&'static str, &'static str); 1]) {
        (StatusCode::SEE_OTHER, [("Location", "/")])
    }

    fn redirect_checked() -> (StatusCode, [(&'static str, &'static str); 1]) {
        crate::permissions::mark_checked();
        (StatusCode::SEE_OTHER, [("Location", "/")])
    }

    fn ok_unchecked() -> &'static str {
        "ok"
    }

    fn ok_checked() -> &'static str {
        crate::permissions::mark_checked();
        "ok"
    }

    fn not_found() -> StatusCode {
        StatusCode::NOT_FOUND
    }

    fn status(method: &str, uri: &str) -> StatusCode {
        let router = Router::new()
            .route("/redirect-unchecked", post(redirect_unchecked))
            .route("/redirect-checked", post(redirect_checked))
            .route("/ok-unchecked", get(ok_unchecked))
            .route("/ok-checked", get(ok_checked))
            .route("/not-found", get(not_found))
            .layer(middleware::from_fn(super::ensure_permissions_checked));
        let request = Request::builder()
            .method(method)
            .uri(uri)
            .body(Body::empty())
            .unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        runtime.block_on(router.oneshot(request)).unwrap().status()
    }

    #[test]
    fn test_an_unchecked_redirect_is_forbidden() {
        assert_eq!(status("POST", "/redirect-unchecked"), StatusCode::FORBIDDEN);
    }

    #[test]
    fn test_a_checked_redirect_passes() {
        assert_eq!(status("POST", "/redirect-checked"), StatusCode::SEE_OTHER);
    }

    #[test]
    fn test_an_unchecked_success_is_forbidden() {
        assert_eq!(status("GET", "/ok-unchecked"), StatusCode::FORBIDDEN);
    }

    #[test]
    fn test_a_checked_success_passes() {
        assert_eq!(status("GET", "/ok-checked"), StatusCode::OK);
    }

    #[test]
    fn test_an_error_keeps_its_status() {
        assert_eq!(status("GET", "/not-found"), StatusCode::NOT_FOUND);
    }

    fn checked_then_panics() -> &'static str {
        crate::permissions::mark_checked();
        panic!("after the check")
    }

    #[test]
    fn test_a_panicking_handlers_check_does_not_pass_the_next_request() {
        let router = Router::new()
            .route("/panics", get(checked_then_panics))
            .route("/ok-unchecked", get(ok_unchecked))
            .layer(middleware::from_fn(super::ensure_permissions_checked))
            .layer(tower_http::catch_panic::CatchPanicLayer::new());
        // One blocking thread, so the second request runs where the first one panicked.
        let runtime = tokio::runtime::Builder::new_current_thread()
            .max_blocking_threads(1)
            .build()
            .unwrap();
        let status = |uri: &str| {
            let request = Request::builder().uri(uri).body(Body::empty()).unwrap();
            runtime
                .block_on(router.clone().oneshot(request))
                .unwrap()
                .status()
        };

        assert_eq!(status("/panics"), StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(status("/ok-unchecked"), StatusCode::FORBIDDEN);
    }
}
