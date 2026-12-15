use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::header;
use axum::middleware::Next;
use axum::response::{Html, IntoResponse, Response};
use tera::{Context, Tera};

#[derive(Clone)]
pub struct ErrorPage(Arc<Tera>);

impl ErrorPage {
    pub fn new(template: &str) -> Self {
        let mut tera = Tera::default();
        tera.add_raw_template("error.html", template)
            .expect("failed to parse error page template");
        Self(Arc::new(tera))
    }

    pub async fn middleware(State(page): State<Self>, req: Request, next: Next) -> Response {
        let wants_json = req
            .headers()
            .get(header::ACCEPT)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|accept| accept.contains("application/json"));
        let resp = next.run(req).await;

        if !resp.status().is_client_error() && !resp.status().is_server_error() {
            return resp;
        }

        let content_type = resp
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok());

        if content_type.is_some_and(|ct| ct.starts_with("application/json")) {
            return resp;
        }

        let status = resp.status();
        let message = status.canonical_reason().unwrap_or("Something went wrong");

        // An API client that asked for JSON gets the usual error shape, not a page.
        if wants_json {
            let body = serde_json::json!({ "errors": [{ "message": message }] });
            return (status, axum::Json(body)).into_response();
        }

        let mut ctx = Context::new();
        ctx.insert("status_code", &status.as_u16());
        ctx.insert("message", &message);

        let html = page
            .0
            .render("error.html", &ctx)
            .unwrap_or_else(|_| format!("<h1>{}</h1><p>{}</p>", status.as_u16(), message));

        (status, Html(html)).into_response()
    }
}

#[cfg(test)]
mod tests {
    use axum::Router;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use axum::middleware;
    use axum::routing::get;
    use tower::ServiceExt;

    use super::ErrorPage;

    async fn _respond(accept: &str) -> (StatusCode, String, String) {
        let router = Router::new()
            .route("/", get(|| async { StatusCode::NOT_FOUND }))
            .layer(middleware::from_fn_with_state(
                ErrorPage::new("<h1>{{ status_code }}</h1>"),
                ErrorPage::middleware,
            ));
        let request = Request::get("/")
            .header("accept", accept)
            .body(Body::empty())
            .unwrap();
        let response = router.oneshot(request).await.unwrap();
        let status = response.status();
        let content_type = response.headers()["content-type"]
            .to_str()
            .unwrap()
            .to_owned();
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        (
            status,
            content_type,
            String::from_utf8(body.to_vec()).unwrap(),
        )
    }

    #[tokio::test]
    async fn test_a_browser_gets_the_error_page() {
        let (status, content_type, body) = _respond("text/html,*/*").await;
        assert_eq!(status, 404);
        assert!(content_type.starts_with("text/html"));
        assert_eq!(body, "<h1>404</h1>");
    }

    #[tokio::test]
    async fn test_an_api_client_gets_json() {
        let (status, content_type, body) = _respond("application/json").await;
        assert_eq!(status, 404);
        assert_eq!(content_type, "application/json");
        assert_eq!(body, r#"{"errors":[{"message":"Not Found"}]}"#);
    }
}
