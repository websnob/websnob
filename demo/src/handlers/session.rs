use axum::extract::Query;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use diesel::prelude::*;
use garde::Validate;
use serde::Deserialize;
use websnob::axum_extra::extract::cookie::CookieJar;

use crate::app_error::AppError;
use crate::models::User;
use crate::schema::users;
use crate::templates::Templates;
use websnob::auth::{Authable, SessionExt};
use websnob::db::DbConn;
use websnob::error::WebsnobError;
use websnob::flash::{FlashExt, redirect};
use websnob::json_or_form::JsonOrForm;
use websnob::middlewares::authenticate_session::safe_return_to;

#[derive(Deserialize, Validate)]
pub struct Credentials {
    #[garde(length(min = 1))]
    pub username: String,
    #[garde(length(min = 1))]
    pub password: String,
    /// The page a signed-out visitor was sent here from, to go back to after signing in.
    #[serde(default)]
    #[garde(skip)]
    pub return_to: Option<String>,
}

#[derive(Deserialize)]
pub struct NewParams {
    return_to: Option<String>,
}

pub fn new(jar: CookieJar, Query(params): Query<NewParams>, mut conn: DbConn, templates: Templates) -> Response {
    let return_to = safe_return_to(params.return_to.as_deref());
    if User::authenticate_jar(&jar, &mut conn).is_some() {
        return (StatusCode::SEE_OTHER, [("Location", return_to.unwrap_or("/items"))]).into_response();
    }
    templates.html("session/new.html", serde_json::json!({ "return_to": return_to }))
}

pub fn create(
    jar: CookieJar,
    mut conn: DbConn,
    JsonOrForm(creds): JsonOrForm<Credentials>,
) -> Result<Response, AppError> {
    let user: Option<User> = users::table
        .filter(users::username.eq(&creds.username))
        .select(User::as_select())
        .first(&mut *conn)
        .optional()?;

    // Checks a password even for an unknown user, so the response time doesn't tell them apart.
    let hash = user.as_ref().map(|user| user.password_hash.as_str());
    let (Some(user), true) = (&user, websnob::bcrypt::verify_user(&creds.password, hash)) else {
        return Err(AppError::from(WebsnobError::one("Invalid credentials")));
    };

    let jar = jar.create_session::<User>(&mut conn, user.id)?.flash_success("Welcome back!");
    Ok(redirect(jar, safe_return_to(creds.return_to.as_deref()).unwrap_or("/items")))
}

pub fn destroy(jar: CookieJar, mut conn: DbConn) -> Result<Response, AppError> {
    let jar = jar.destroy_session(&mut conn)?.flash_success("You have been signed out.");
    Ok(redirect(jar, "/"))
}

#[cfg(test)]
mod tests {
    use crate::test_config::TestApp;

    #[tokio::test]
    async fn test_new_create_success() {
        let mut app = TestApp::new().await;
        let username = format!("user-{}", app.index);
        app.get("/session/new")
            .await
            .fill_input("username", &username)
            .fill_input("password", "password")
            .click_button("Sign in")
            .await;
        assert_eq!(app.status(), 200);
        assert!(app.has_text("Welcome back!"));
        assert!(app.has_text("Items"));

        // The flash is shown once.
        app.get("/items").await;
        assert_eq!(app.status(), 200);
        assert!(!app.has_text("Welcome back!"));
    }

    #[tokio::test]
    async fn test_create_wrong_password() {
        let mut app = TestApp::new().await;
        let username = format!("user-{}", app.index);
        app.get("/session/new")
            .await
            .fill_input("username", &username)
            .fill_input("password", "wrong")
            .click_button("Sign in")
            .await;
        assert_eq!(app.status(), 422);
        assert_eq!(app.json()["errors"][0]["message"], "Invalid credentials");
    }

    #[tokio::test]
    async fn test_create_unknown_user() {
        let mut app = TestApp::new().await;
        app.get("/session/new")
            .await
            .fill_input("username", "nobody")
            .fill_input("password", "password")
            .click_button("Sign in")
            .await;
        assert_eq!(app.status(), 422);
        assert_eq!(app.json()["errors"][0]["message"], "Invalid credentials");
    }

    #[tokio::test]
    async fn test_new_redirects_when_signed_in() {
        let mut app = TestApp::new().await;
        app.login("user").get("/session/new").await;
        assert_eq!(app.status(), 200);
        assert!(app.has_text("New Item"));
    }

    #[tokio::test]
    async fn test_destroy() {
        let mut app = TestApp::new().await;
        app.login("user").get("/").await.click_button("Sign out").await;
        assert_eq!(app.status(), 200);
        assert!(app.has_text("You have been signed out."));
    }

    #[tokio::test]
    async fn test_destroy_revokes_the_token() {
        let mut app = TestApp::new().await;
        app.login("user").delete("/session").await;
        assert_eq!(app.status(), 200);

        // A copy of the old cookie, as a stolen one would be, no longer works.
        app.login("user").get("/items").await;
        assert!(app.has_button("Sign in"));
    }

    #[tokio::test]
    async fn test_items_require_sign_in() {
        let mut app = TestApp::new().await;
        app.get("/items").await;
        assert_eq!(app.status(), 200);
        assert!(app.has_button("Sign in"));
        assert!(!app.has_text("New Item"));
    }

    #[tokio::test]
    async fn test_items_require_sign_in_for_api_clients() {
        let mut app = TestApp::new().await;
        app.set_header("accept", "application/json");
        app.get("/items").await;
        assert_eq!(app.status(), 401);
    }

    #[tokio::test]
    async fn test_sign_in_returns_to_the_page_asked_for() {
        let mut app = TestApp::new().await;
        let username = format!("user-{}", app.index);
        app.get("/items/new")
            .await
            .fill_input("username", &username)
            .fill_input("password", "password")
            .click_button("Sign in")
            .await;
        assert_eq!(app.status(), 200);
        assert!(app.has_text("Welcome back!"));
        assert!(app.has_button("Create"));
    }

    #[tokio::test]
    async fn test_sign_in_never_returns_to_another_site() {
        let mut app = TestApp::new().await;
        let username = format!("user-{}", app.index);
        app.get("/session/new?return_to=//evil.example")
            .await
            .fill_input("username", &username)
            .fill_input("password", "password")
            .click_button("Sign in")
            .await;
        assert_eq!(app.status(), 200);
        assert!(app.has_text("New Item"));
    }

    #[tokio::test]
    async fn test_create_from_another_site_is_refused() {
        let mut app = TestApp::new().await;
        app.set_header("origin", "https://evil.example");
        let body = format!("username=user-{}&password=password", app.index);
        app.post_form("/session", &body).await;
        assert_eq!(app.status(), 403);
    }

    #[tokio::test]
    async fn test_route_validation() {
        TestApp::validate_route("/session/new").await;
        TestApp::validate_route("/session").await;
    }
}
