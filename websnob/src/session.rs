//! The session: an encrypted cookie, like Rails' `CookieStore`, holding who is signed in and the app's values; signing out bumps the account's `session_epoch`, which older cookies then no longer match.

use std::sync::{Arc, Mutex, OnceLock};

use axum::extract::{FromRequestParts, Request};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, header};
use axum::middleware::Next;
use axum::response::Response;
use axum_extra::extract::cookie::{Cookie, CookieJar, SameSite};
use chrono::{DateTime, Utc};
use diesel::pg::PgConnection;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::auth::SessionAuthable;
use crate::error::WebsnobError;

pub const COOKIE_NAME: &str = "session";

/// Who a session is signed in as, until when, and with which of the account's session epochs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SignIn {
    pub authable_type: String,
    pub authable_id: i64,
    pub session_epoch: i64,
    pub expires_at: DateTime<Utc>,
    /// Whether the cookie outlives the browser session, until `expires_at`.
    pub persistent: bool,
}

impl SignIn {
    /// A sign-in as `authable` from now, lasting `T::SESSION_MAX_AGE_HOURS`.
    pub fn of<T: SessionAuthable>(authable: &T) -> SignIn {
        SignIn {
            authable_type: T::AUTHABLE_TYPE.to_owned(),
            authable_id: authable.authable_id(),
            session_epoch: authable.session_epoch(),
            expires_at: crate::clock::now() + chrono::Duration::hours(T::SESSION_MAX_AGE_HOURS),
            persistent: T::PERSISTENT_COOKIE,
        }
    }

    /// Whether this signs in a `T` and hasn't expired; the epoch is checked when the account is loaded.
    pub fn is_live_for<T: SessionAuthable>(&self) -> bool {
        self.authable_type == T::AUTHABLE_TYPE && self.expires_at > crate::clock::now()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Data {
    sign_in: Option<SignIn>,
    /// The sign-in that `Session::impersonate` set aside, for `stop_impersonating` to restore.
    impersonator: Option<SignIn>,
    values: Map<String, Value>,
}

/// The request's session, which the `session` middleware saves back to the cookie if a handler changed it.
#[derive(Clone)]
pub struct Session(Arc<Mutex<(Data, bool)>>);

impl Session {
    /// The session a request's cookie carries; empty without one, or when it doesn't decrypt.
    pub fn from_headers(headers: &HeaderMap) -> Session {
        let jar = CookieJar::from_headers(headers);
        let data = jar
            .get(COOKIE_NAME)
            .and_then(|c| decode(c.value()))
            .unwrap_or_default();
        Session(Arc::new(Mutex::new((data, false))))
    }

    fn data(&self) -> Data {
        self.0.lock().unwrap().0.clone()
    }

    fn change(&self, f: impl FnOnce(&mut Data)) {
        let mut state = self.0.lock().unwrap();
        f(&mut state.0);
        state.1 = true;
    }

    /// The value saved under `key`; `None` also when it no longer parses as a `V`, as after `V` changed shape.
    pub fn get<V: DeserializeOwned>(&self, key: &str) -> Option<V> {
        serde_json::from_value(self.data().values.get(key)?.clone()).ok()
    }

    /// Saves `value` under `key` until sign-in or sign-out. The cookie must stay under 4 KB in all.
    pub fn insert<V: Serialize>(&self, key: &str, value: &V) {
        let value = serde_json::to_value(value).expect("a session value must serialize to JSON");
        self.change(|data| drop(data.values.insert(key.to_owned(), value)))
    }

    pub fn remove(&self, key: &str) {
        self.change(|data| drop(data.values.remove(key)))
    }

    /// Who the cookie says is signed in, unchecked: `SessionAuthable::from_session` checks it against the database.
    pub fn signed_in(&self) -> Option<SignIn> {
        self.data().sign_in
    }

    /// Signs in as `authable` in a fresh session: the values saved before are dropped.
    pub fn sign_in<T: SessionAuthable>(&self, authable: &T) {
        self.change(|data| {
            *data = Data {
                sign_in: Some(SignIn::of(authable)),
                ..Data::default()
            }
        })
    }

    /// Ends this session, and every other of the account signed in (`SessionAuthable::end_sessions`) if the session is still valid.
    pub fn sign_out<T: SessionAuthable>(
        &self,
        conn: &mut PgConnection,
    ) -> Result<(), WebsnobError> {
        match T::from_session(self, conn) {
            Ok(authable) => drop(
                T::end_sessions(conn, authable.authable_id())
                    .map_err(|e| WebsnobError::from_diesel(e, &[]))?,
            ),
            Err(WebsnobError::Unauthorized) => {}
            Err(error) => return Err(error),
        }
        self.clear();
        Ok(())
    }

    /// Ends this session only, as when its account was just deleted.
    pub fn clear(&self) {
        self.change(|data| *data = Data::default())
    }

    /// Signs in as `authable` while keeping the current sign-in for `stop_impersonating`.
    pub fn impersonate<T: SessionAuthable>(&self, authable: &T) {
        self.change(|data| {
            *data = Data {
                impersonator: data.sign_in.take(),
                sign_in: Some(SignIn::of(authable)),
                ..Data::default()
            }
        })
    }

    pub fn is_impersonating(&self) -> bool {
        self.data().impersonator.is_some()
    }

    /// Signs back in as whoever impersonated; false, changing nothing, when nobody did.
    pub fn stop_impersonating(&self) -> bool {
        let Some(impersonator) = self.data().impersonator else {
            return false;
        };
        self.change(|data| {
            *data = Data {
                sign_in: Some(impersonator),
                ..Data::default()
            }
        });
        true
    }

    /// The `Set-Cookie` a response needs: none unless the session changed, a removal once it's empty.
    fn set_cookie(&self) -> Option<Cookie<'static>> {
        let (data, changed) = self.0.lock().unwrap().clone();
        if !changed {
            return None;
        }
        if data == Data::default() {
            let mut removal = cookie(String::new());
            removal.make_removal();
            return Some(removal);
        }
        let mut cookie = cookie(encode(&data));
        if let Some(sign_in) = data.sign_in.filter(|s| s.persistent) {
            cookie.set_expires(
                time::OffsetDateTime::from_unix_timestamp(sign_in.expires_at.timestamp()).ok(),
            );
        }
        Some(cookie)
    }
}

impl<S: Send + Sync> FromRequestParts<S> for Session {
    type Rejection = WebsnobError;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        parts
            .extensions
            .get::<Session>()
            .cloned()
            .ok_or_else(|| WebsnobError::Internal {
                msg: "No session on the request".into(),
                hint: Some("Add the `session` middleware; `default_middleware` does.".into()),
                backtrace: std::backtrace::Backtrace::force_capture(),
            })
    }
}

/// Puts the request's `Session` on it, and saves the session to its cookie if the handler changed it.
pub async fn session(mut req: Request, next: Next) -> Response {
    let session = Session::from_headers(req.headers());
    req.extensions_mut().insert(session.clone());
    let mut response = next.run(req).await;
    if let Some(cookie) = session.set_cookie() {
        let encoded = cookie.encoded().to_string();
        if encoded.len() > 4096 {
            tracing::error!(
                bytes = encoded.len(),
                "the session cookie is too large for browsers to keep"
            );
        }
        let value = HeaderValue::from_str(&encoded).expect("an encoded cookie is a valid header");
        response.headers_mut().append(header::SET_COOKIE, value);
    }
    response
}

/// The cookie value of a session signed in as `sign_in`: how tests sign in without the sign-in form.
pub fn cookie_value(sign_in: SignIn) -> String {
    encode(&Data {
        sign_in: Some(sign_in),
        ..Data::default()
    })
}

// Secure outside debug builds, where the app is served over https.
fn cookie(value: String) -> Cookie<'static> {
    let cookie = Cookie::build((COOKIE_NAME, value))
        .http_only(true)
        .path("/")
        .same_site(SameSite::Lax);
    cookie.secure(!cfg!(debug_assertions)).build()
}

// The private jar encrypts and authenticates with AES-256-GCM, binding the value to the cookie's name.
fn encode(data: &Data) -> String {
    let mut jar = cookie::CookieJar::new();
    jar.private_mut(key()).add(cookie::Cookie::new(
        COOKIE_NAME,
        serde_json::to_string(data).unwrap(),
    ));
    jar.get(COOKIE_NAME).unwrap().value().to_owned()
}

fn decode(value: &str) -> Option<Data> {
    let cookie = cookie::CookieJar::new()
        .private(key())
        .decrypt(cookie::Cookie::new(COOKIE_NAME, value.to_owned()))?;
    serde_json::from_str(cookie.value()).ok()
}

/// The key the cookie is encrypted with, from the `SESSION_KEY` setting: 64 hex digits.
fn key() -> &'static cookie::Key {
    static KEY: OnceLock<cookie::Key> = OnceLock::new();
    KEY.get_or_init(|| {
        let bytes = hex::decode(crate::secrets::get("SESSION_KEY"))
            .ok()
            .filter(|bytes| bytes.len() >= 32);
        cookie::Key::derive_from(
            &bytes
                .expect("SESSION_KEY must be 64 hex digits; make one with `openssl rand -hex 32`"),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sign_in(id: i64) -> SignIn {
        let expires_at = crate::clock::now() + chrono::Duration::hours(1);
        SignIn {
            authable_type: "Member".into(),
            authable_id: id,
            session_epoch: 0,
            expires_at,
            persistent: false,
        }
    }

    fn session_with(value: &str) -> Session {
        crate::secrets::set_env(crate::secrets::Env::Test);
        let mut headers = HeaderMap::new();
        headers.insert(
            header::COOKIE,
            format!("{COOKIE_NAME}={value}").parse().unwrap(),
        );
        Session::from_headers(&headers)
    }

    // The session the next request gets from `session`'s Set-Cookie.
    fn round_trip(session: &Session) -> Session {
        session_with(session.set_cookie().expect("the session changed").value())
    }

    #[test]
    fn test_values_and_sign_in_survive_the_round_trip_encrypted() {
        let session = session_with("");
        session.insert("filters", &vec!["hunter2"]);
        session.change(|data| data.sign_in = Some(sign_in(7)));
        let cookie = session.set_cookie().unwrap();
        assert!(!cookie.value().contains("hunter2"), "{}", cookie.value());
        assert_eq!(
            (cookie.http_only(), cookie.same_site(), cookie.path()),
            (Some(true), Some(SameSite::Lax), Some("/"))
        );

        let next = round_trip(&session);
        assert_eq!(
            next.get::<Vec<String>>("filters"),
            Some(vec!["hunter2".into()])
        );
        assert_eq!(
            next.get::<String>("filters"),
            None,
            "a value of another shape"
        );
        assert_eq!(next.signed_in(), session.signed_in());
    }

    #[test]
    fn test_a_tampered_or_forged_cookie_is_an_empty_session() {
        let mut tampered = cookie_value(sign_in(7)).into_bytes();
        tampered[10] = if tampered[10] == b'A' { b'B' } else { b'A' };
        let tampered = String::from_utf8(tampered).unwrap();
        for forged in [
            tampered.as_str(),
            r#"{"sign_in":{"authable_id":1}}"#,
            "garbage",
        ] {
            assert_eq!(session_with(forged).signed_in(), None, "{forged}");
        }
    }

    #[test]
    fn test_only_a_changed_session_sets_a_cookie_and_an_emptied_one_removes_it() {
        let session = session_with(&cookie_value(sign_in(7)));
        assert!(session.signed_in().is_some());
        assert!(session.set_cookie().is_none());
        session.clear();
        assert_eq!(
            session.set_cookie().unwrap().max_age(),
            Some(time::Duration::ZERO)
        );
    }

    #[test]
    fn test_impersonation_restores_the_impersonator() {
        let session = session_with(&cookie_value(sign_in(1)));
        assert!(!session.stop_impersonating());
        session.change(|data| data.impersonator = data.sign_in.replace(sign_in(2)));
        let next = round_trip(&session);
        assert!(next.is_impersonating());
        assert_eq!(next.signed_in().unwrap().authable_id, 2);
        assert!(next.stop_impersonating());
        assert!(!next.is_impersonating());
        assert_eq!(next.signed_in().unwrap().authable_id, 1);
    }

    #[test]
    fn test_only_a_persistent_sign_in_outlives_the_browser() {
        let session = session_with("");
        session.change(|data| data.sign_in = Some(sign_in(1)));
        assert_eq!(session.set_cookie().unwrap().expires(), None);
        session.change(|data| data.sign_in.as_mut().unwrap().persistent = true);
        assert!(session.set_cookie().unwrap().expires_datetime().is_some());
    }
}
