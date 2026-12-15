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
        let hash = app.text();
        // A full sha1, or `unknown` before the first commit.
        assert!(hash.len() == 40 || hash == "unknown", "{hash}");
    }
}
