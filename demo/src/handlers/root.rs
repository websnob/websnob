use axum::response::Response;

use crate::templates::Templates;

pub async fn index(templates: Templates) -> Response {
    templates.html("index.html", ())
}

#[cfg(test)]
mod tests {
    use crate::test_config::TestApp;

    #[tokio::test]
    async fn test_index_signed_out() {
        let mut app = TestApp::new().await;
        app.get("/").await;
        assert_eq!(app.status(), 200);
        assert!(app.has_text("Welcome to Demo"));
        assert!(app.has_text("Sign in"));
    }

    #[tokio::test]
    async fn test_index_signed_in() {
        let mut app = TestApp::new().await;
        app.login("user").get("/").await;
        assert_eq!(app.status(), 200);
        assert!(app.has_text(&format!("user-{}", app.index)));
        assert!(app.has_text("Sign out"));
    }

    #[tokio::test]
    async fn test_static_files_are_served() {
        let mut app = TestApp::new().await;
        for path in ["/static/vendor/daisyui.css", "/static/websnob.js"] {
            app.get(path).await;
            assert_eq!(app.status(), 200, "{path}");
        }
    }
}
