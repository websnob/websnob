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
