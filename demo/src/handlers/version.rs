pub async fn version() -> &'static str {
    crate::APP.git_hash
}

#[cfg(test)]
mod tests {
    use crate::test_config::TestApp;

    #[tokio::test]
    async fn test_version() {
        let mut app = TestApp::new().await;
        app.get("/version").await;
        assert_eq!(app.status(), 200);
        assert_eq!(app.text().len(), 40); // full sha1 hex length
    }
}
