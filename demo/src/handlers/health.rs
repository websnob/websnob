pub async fn health_check() -> &'static str {
    "I'm still fast!"
}

#[cfg(test)]
mod tests {
    use crate::test_config::TestApp;

    #[tokio::test]
    async fn test_health_check() {
        let mut app = TestApp::new().await;
        app.get("/health").await;
        assert_eq!(app.status(), 200);
        assert_eq!(app.text(), "I'm still fast!");
    }
}
