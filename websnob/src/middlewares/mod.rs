pub mod authenticate_bearer;
pub mod authenticate_session;
pub mod ensure_permissions_checked;
pub mod error_page;
pub mod flash;
pub mod host_authorization;
pub mod identify_session;
pub mod log_request;
pub mod report_validation_errors;
pub mod request_timeout;
pub mod same_origin_writes;
pub mod secure_cookies;
pub mod security_headers;
pub mod simulated_latency;
pub mod ssl;

pub use authenticate_bearer::authenticate_bearer;
pub use authenticate_session::authenticate_session;
pub use ensure_permissions_checked::ensure_permissions_checked;
pub use error_page::ErrorPage;
pub use flash::flash_messages;
pub use host_authorization::host_authorization;
pub use identify_session::identify_session;
pub use log_request::log_request;
pub use report_validation_errors::report_validation_errors;
pub use request_timeout::request_timeout;
pub use same_origin_writes::same_origin_writes;
pub use secure_cookies::secure_cookies;
pub use security_headers::security_headers;
pub use simulated_latency::simulated_latency;
pub use ssl::ssl;

use std::time::Duration;

use axum::Router;
use axum::http::{HeaderValue, StatusCode};
use axum::middleware;
use axum::response::{IntoResponse, Response};
use tower::ServiceBuilder;
use tower_http::catch_panic::CatchPanicLayer;
use tower_http::cors::CorsLayer;
use tower_http::request_id::{MakeRequestUuid, PropagateRequestIdLayer, SetRequestIdLayer};

use crate::monitoring_backend;

/// How long a request may take before it ends with a 503 (see [`request_timeout`]).
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

pub fn default_middleware(
    router: Router<()>,
    domain: &'static str,
    error_page_template: &str,
) -> Router<()> {
    let router = router.layer(
        ServiceBuilder::new()
            .layer(SetRequestIdLayer::x_request_id(MakeRequestUuid))
            .layer(PropagateRequestIdLayer::x_request_id())
            .layer(middleware::from_fn(log_request))
            .layer(middleware::from_fn(host_authorization(domain)))
            .layer(middleware::from_fn(ssl))
            .layer(middleware::from_fn(secure_cookies))
            .layer(middleware::from_fn(security_headers))
            .layer(cors_layer(domain))
            .layer(middleware::from_fn(same_origin_writes))
            .layer(middleware::from_fn(flash_messages))
            .layer(middleware::from_fn(crate::session::session))
            .layer(middleware::from_fn_with_state(
                ErrorPage::new(error_page_template),
                ErrorPage::middleware,
            ))
            // Inside `ErrorPage`, so a timed-out visitor sees the error page rather than a blank one.
            .layer(middleware::from_fn_with_state(
                REQUEST_TIMEOUT,
                request_timeout,
            ))
            // Innermost, so a panic becomes a 500 that every layer above sees: `ErrorPage`
            // renders it and monitoring records the request as failed.
            .layer(CatchPanicLayer::custom(panic_response)),
    );
    // Outermost, so monitoring times the whole request and sees what every other layer did.
    monitoring_backend::instrument_router(router)
}

/// Without this a panicking handler drops the connection: no response, no error page.
/// The panic has already been reported, hence the `panic` field (see `Monitoring::tracing_layer`);
/// tower-http's default handler would log it as a second error.
fn panic_response(panic: Box<dyn std::any::Any + Send + 'static>) -> Response {
    tracing::error!(panic = %crate::schedule::panic_message(&*panic), "request handler panicked");
    StatusCode::INTERNAL_SERVER_ERROR.into_response()
}

fn cors_layer(domain: &str) -> CorsLayer {
    if cfg!(debug_assertions) {
        CorsLayer::permissive()
    } else {
        let origin: HeaderValue = format!("https://{domain}")
            .parse()
            .expect("invalid CORS origin");
        CorsLayer::new().allow_origin([origin])
    }
}

#[cfg(test)]
mod tests {
    use axum::Router;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use tower::ServiceExt;

    fn boom() -> &'static str {
        panic!("boom")
    }

    #[test]
    fn test_a_panicking_handler_gets_the_error_page() {
        let router = super::default_middleware(
            Router::new().route("/boom", crate::spawn_blocking::get(boom)),
            "localhost",
            "<h1>{{ status_code }} {{ message }}</h1>",
        );
        let request = Request::builder().uri("/boom").body(Body::empty()).unwrap();

        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        let (status, body) = runtime.block_on(async {
            let response = router.oneshot(request).await.unwrap();
            let status = response.status();
            let body = axum::body::to_bytes(response.into_body(), usize::MAX)
                .await
                .unwrap();
            (status, String::from_utf8(body.to_vec()).unwrap())
        });

        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(body, "<h1>500 Internal Server Error</h1>");
    }

    #[test]
    fn test_a_timed_out_request_gets_a_503_error_page() {
        let router = super::default_middleware(
            Router::new().route(
                "/slow",
                axum::routing::get(|| async {
                    tokio::time::sleep(super::REQUEST_TIMEOUT * 2).await;
                    "too late"
                }),
            ),
            "localhost",
            "<h1>{{ status_code }} {{ message }}</h1>",
        );
        let request = Request::builder().uri("/slow").body(Body::empty()).unwrap();

        // Paused time jumps straight to the timeout instead of waiting 30 seconds.
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .start_paused(true)
            .build()
            .unwrap();
        let (status, body) = runtime.block_on(async {
            let response = router.oneshot(request).await.unwrap();
            let status = response.status();
            let body = axum::body::to_bytes(response.into_body(), usize::MAX)
                .await
                .unwrap();
            (status, String::from_utf8(body.to_vec()).unwrap())
        });

        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(body, "<h1>503 Service Unavailable</h1>");
    }
}
