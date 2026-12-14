use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum_extra::extract::cookie::{Cookie, CookieJar, SameSite};
use serde::{Deserialize, Serialize};

pub const COOKIE_NAME: &str = "_flash";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Flash {
    pub kind: String,
    pub message: String,
}

fn set(jar: CookieJar, kind: &str, message: impl Into<String>) -> CookieJar {
    let mut flashes: Vec<Flash> = jar
        .get(COOKIE_NAME)
        .and_then(|c| serde_json::from_str(c.value()).ok())
        .unwrap_or_default();
    flashes.push(Flash {
        kind: kind.into(),
        message: message.into(),
    });
    let value = serde_json::to_string(&flashes).unwrap();
    jar.add(
        Cookie::build((COOKIE_NAME, value))
            .path("/")
            .http_only(true)
            .same_site(SameSite::Lax),
    )
}

pub trait FlashExt {
    fn flash_success(self, message: impl Into<String>) -> CookieJar;
    fn flash_error(self, message: impl Into<String>) -> CookieJar;
    fn flash_info(self, message: impl Into<String>) -> CookieJar;
}

impl FlashExt for CookieJar {
    fn flash_success(self, message: impl Into<String>) -> CookieJar {
        set(self, "success", message)
    }

    fn flash_error(self, message: impl Into<String>) -> CookieJar {
        set(self, "error", message)
    }

    fn flash_info(self, message: impl Into<String>) -> CookieJar {
        set(self, "info", message)
    }
}

/// A 303 to `location` carrying the jar's cookies, flashes and session changes included.
pub fn redirect(jar: CookieJar, location: impl AsRef<str>) -> Response {
    (
        StatusCode::SEE_OTHER,
        [(header::LOCATION, location.as_ref())],
        jar,
    )
        .into_response()
}

/// A 303 to `location` that shows `message` as a success flash there: how a write answers.
pub fn redirect_with_flash(
    jar: CookieJar,
    location: impl AsRef<str>,
    message: impl Into<String>,
) -> Response {
    redirect(jar.flash_success(message), location)
}

/// Extractor that reads flash messages from the cookie jar.
pub struct Flashes(pub Vec<Flash>);

impl<S: Send + Sync> FromRequestParts<S> for Flashes {
    type Rejection = StatusCode;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        Ok(Flashes(read(&parts.headers)))
    }
}

/// The flash messages a request's cookie carries, empty when there are none.
pub fn read(headers: &axum::http::HeaderMap) -> Vec<Flash> {
    CookieJar::from_headers(headers)
        .get(COOKIE_NAME)
        .and_then(|c| serde_json::from_str(c.value()).ok())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use axum::http::{StatusCode, header};
    use axum_extra::extract::cookie::CookieJar;

    use super::{Flash, redirect, redirect_with_flash};

    // Reads the flashes back the way the next request's `Flashes` extractor will.
    fn flashes(response: &axum::response::Response) -> Vec<Flash> {
        let set_cookie = response.headers()[header::SET_COOKIE].to_str().unwrap();
        let mut headers = axum::http::HeaderMap::new();
        headers.insert(
            header::COOKIE,
            set_cookie.split(';').next().unwrap().parse().unwrap(),
        );
        let jar = CookieJar::from_headers(&headers);
        serde_json::from_str(jar.get(super::COOKIE_NAME).unwrap().value()).unwrap()
    }

    #[test]
    fn test_redirect_with_flash() {
        let response = redirect_with_flash(CookieJar::new(), "/items", "Item created.");
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        assert_eq!(response.headers()[header::LOCATION], "/items");
        let flashes = flashes(&response);
        assert_eq!(flashes.len(), 1);
        assert_eq!(
            (flashes[0].kind.as_str(), flashes[0].message.as_str()),
            ("success", "Item created.")
        );
    }

    #[test]
    fn test_redirect_keeps_the_jars_flashes() {
        let jar = super::FlashExt::flash_error(CookieJar::new(), "Nope.");
        let response = redirect(jar, String::from("/items/1"));
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        assert_eq!(response.headers()[header::LOCATION], "/items/1");
        assert_eq!(flashes(&response)[0].kind, "error");
    }
}
