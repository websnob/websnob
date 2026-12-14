use axum::http::StatusCode;

pub async fn not_found() -> StatusCode {
    StatusCode::NOT_FOUND
}

#[cfg(test)]
mod tests {
    use crate::test_config::TestApp;

    #[tokio::test]
    async fn test_not_found() {
        let mut app = TestApp::new().await;
        app.get("/nonexistent-page").await;
        assert_eq!(app.status(), 404);
        assert!(app.has_text("Not Found"));
    }
}
