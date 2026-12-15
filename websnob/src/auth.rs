use std::ops::Deref;

use axum::extract::{FromRequestParts, Request};
use axum::http::request::Parts;
use axum_extra::extract::cookie::{Cookie, CookieJar, SameSite};
use diesel::pg::PgConnection;
use diesel::prelude::*;

use crate::error::WebsnobError;
use crate::monitoring_backend;

pub trait Authable: Clone + Send + Sync + 'static {
    const AUTHABLE_TYPE: &'static str;
    fn authenticate(token: &str, conn: &mut PgConnection) -> Result<Self, WebsnobError>;

    /// The primary key; what `sessions.authable_id` points at.
    fn authable_id(&self) -> i64;

    /// How long the session cookie lasts; `None` ends it with the browser session.
    const COOKIE_MAX_AGE_HOURS: Option<i64> = None;

    /// Where `authenticate_session` sends a signed-out browser: this account type's sign-in page.
    const SIGN_IN_PATH: &'static str = "/session/new";

    fn authenticate_jar(jar: &CookieJar, conn: &mut PgConnection) -> Option<Self> {
        let token = jar.get("session")?.value();
        Self::authenticate(token, conn).ok()
    }
}

/// Marks everything monitoring records for the rest of the request with who made it, so an
/// issue shows how many users it affects and can be searched by user.
pub(crate) fn monitor_user<T: Authable>(authable: &T, req: &mut Request) {
    let monitored_user =
        monitoring_backend::monitored_user(T::AUTHABLE_TYPE, authable.authable_id());
    req.extensions_mut().insert(monitored_user);
}

pub struct Auth<T: Authable>(pub T);

impl<T: Authable> Deref for Auth<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.0
    }
}

impl<S: Send + Sync, T: Authable> FromRequestParts<S> for Auth<T> {
    type Rejection = WebsnobError;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        parts
            .extensions
            .get::<T>()
            .cloned()
            .map(Auth)
            .ok_or(WebsnobError::Unauthorized)
    }
}

pub fn generate_token() -> String {
    use rand::Rng;
    let bytes: [u8; 32] = rand::rng().random();
    hex::encode(bytes)
}

// The columns of the `sessions` table every app has that websnob reads and writes.
diesel::table! {
    sessions (id) {
        id -> Int8,
        authable_id -> Int8,
        authable_type -> Text,
        token -> Text,
    }
}

/// The `table` row that `token` signs in as `T`, unless its session is older than `max_age_hours`: the usual `Authable::authenticate`.
pub fn find_by_session<T>(
    conn: &mut PgConnection,
    token: &str,
    table: &'static str,
    max_age_hours: i64,
) -> Result<T, WebsnobError>
where
    T: Authable + diesel::QueryableByName<diesel::pg::Pg>,
{
    use diesel::sql_types::{Text, Timestamptz};
    let expires_after = crate::clock::now() - chrono::Duration::hours(max_age_hours);
    diesel::sql_query(format!(
        "SELECT \"{table}\".* FROM \"{table}\" JOIN sessions ON sessions.authable_id = \"{table}\".id \
         WHERE sessions.token = $1 AND sessions.authable_type = $2 AND sessions.created_at > $3"
    ))
    .bind::<Text, _>(token)
    .bind::<Text, _>(T::AUTHABLE_TYPE)
    .bind::<Timestamptz, _>(expires_after)
    .get_result(conn)
    .map_err(|error| match error {
        diesel::result::Error::NotFound => WebsnobError::Unauthorized,
        // A database that fails is not a signed-out user.
        error => WebsnobError::from_diesel(error, &[]),
    })
}

/// Signing in and out: a `sessions` row and the `session` cookie holding its token.
pub trait SessionExt {
    fn create_session<T: Authable>(
        self,
        conn: &mut PgConnection,
        authable_id: i64,
    ) -> QueryResult<CookieJar>;
    fn destroy_session(self, conn: &mut PgConnection) -> QueryResult<CookieJar>;
}

impl SessionExt for CookieJar {
    fn create_session<T: Authable>(
        self,
        conn: &mut PgConnection,
        authable_id: i64,
    ) -> QueryResult<CookieJar> {
        let token = generate_token();
        diesel::insert_into(sessions::table)
            .values((
                sessions::authable_id.eq(authable_id),
                sessions::authable_type.eq(T::AUTHABLE_TYPE),
                sessions::token.eq(&token),
            ))
            .execute(conn)?;
        Ok(self.add(session_cookie::<T>(token)))
    }

    fn destroy_session(self, conn: &mut PgConnection) -> QueryResult<CookieJar> {
        let token = self
            .get("session")
            .map(|c| c.value().to_owned())
            .unwrap_or_default();
        // Reports a failed delete, rather than saying signed out while the token still works.
        diesel::delete(sessions::table.filter(sessions::token.eq(&token))).execute(conn)?;
        Ok(self.remove(_cookie("session", String::new())))
    }
}

/// The `session` cookie for a token of `T`, lasting `T::COOKIE_MAX_AGE_HOURS`.
pub fn session_cookie<T: Authable>(token: String) -> Cookie<'static> {
    let mut cookie = _cookie("session", token);
    if let Some(hours) = T::COOKIE_MAX_AGE_HOURS {
        cookie.set_max_age(time::Duration::hours(hours));
    }
    cookie
}

// Secure outside debug builds, where the app is served over https.
fn _cookie(name: &'static str, value: String) -> Cookie<'static> {
    Cookie::build((name, value))
        .http_only(true)
        .path("/")
        .same_site(SameSite::Lax)
        .secure(!cfg!(debug_assertions))
        .build()
}

pub trait CookieJarExt {
    fn save_impersonator(self) -> CookieJar;
    fn impersonator_token(&self) -> Option<String>;
    fn restore_impersonator(self, token: &str) -> CookieJar;
}

impl CookieJarExt for CookieJar {
    fn save_impersonator(self) -> CookieJar {
        let token = self
            .get("session")
            .map(|c| c.value().to_owned())
            .unwrap_or_default();
        let cookie = _cookie("impersonator_session", token);
        self.add(cookie)
    }

    fn impersonator_token(&self) -> Option<String> {
        self.get("impersonator_session")
            .map(|c| c.value().to_owned())
    }

    fn restore_impersonator(self, token: &str) -> CookieJar {
        let jar = self.add(_cookie("session", token.to_owned()));
        let removal = _cookie("impersonator_session", String::new());
        jar.remove(removal)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone)]
    struct BrowserSession;

    impl Authable for BrowserSession {
        const AUTHABLE_TYPE: &'static str = "BrowserSession";
        fn authenticate(_token: &str, _conn: &mut PgConnection) -> Result<Self, WebsnobError> {
            Err(WebsnobError::Unauthorized)
        }
        fn authable_id(&self) -> i64 {
            1
        }
    }

    #[derive(Clone)]
    struct Remembered;

    impl Authable for Remembered {
        const AUTHABLE_TYPE: &'static str = "Remembered";
        const COOKIE_MAX_AGE_HOURS: Option<i64> = Some(24);
        fn authenticate(_token: &str, _conn: &mut PgConnection) -> Result<Self, WebsnobError> {
            Err(WebsnobError::Unauthorized)
        }
        fn authable_id(&self) -> i64 {
            1
        }
    }

    #[test]
    fn session_cookie_is_http_only_and_same_site() {
        let cookie = session_cookie::<BrowserSession>("token".into());
        assert_eq!((cookie.name(), cookie.value()), ("session", "token"));
        assert_eq!(cookie.http_only(), Some(true));
        assert_eq!(cookie.path(), Some("/"));
        assert_eq!(cookie.same_site(), Some(SameSite::Lax));
        // Tests are debug builds, served over plain http.
        assert_eq!(cookie.secure(), Some(false));
    }

    #[test]
    fn session_cookie_ends_with_the_browser_unless_the_authable_sets_a_max_age() {
        assert_eq!(session_cookie::<BrowserSession>("t".into()).max_age(), None);
        assert_eq!(
            session_cookie::<Remembered>("t".into()).max_age(),
            Some(time::Duration::hours(24))
        );
    }
    #[derive(Clone, Debug, diesel::QueryableByName)]
    struct Member {
        #[diesel(sql_type = diesel::sql_types::BigInt)]
        id: i64,
        #[diesel(sql_type = diesel::sql_types::Text)]
        name: String,
    }

    impl Authable for Member {
        const AUTHABLE_TYPE: &'static str = "Member";
        fn authenticate(token: &str, conn: &mut PgConnection) -> Result<Self, WebsnobError> {
            find_by_session(conn, token, "members", 24)
        }
        fn authable_id(&self) -> i64 {
            self.id
        }
    }

    // A connection whose sessions and members are temporary tables, gone when the test transaction rolls back.
    fn conn_with_a_member() -> PgConnection {
        use diesel::connection::SimpleConnection;
        crate::secrets::set_env(crate::secrets::Env::Test);
        let url = crate::secrets::get("DATABASE_URL");
        crate::db::find_or_create_database(&url);
        let mut conn = PgConnection::establish(&url).unwrap();
        conn.begin_test_transaction().unwrap();
        conn.batch_execute(
            "CREATE TEMP TABLE sessions (id BIGINT GENERATED ALWAYS AS IDENTITY, authable_id BIGINT NOT NULL, \
             authable_type TEXT NOT NULL, token TEXT NOT NULL, created_at TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT now()); \
             CREATE TEMP TABLE members (id BIGINT PRIMARY KEY, name TEXT NOT NULL); \
             INSERT INTO members VALUES (1, 'Ada'), (2, 'Bob'); \
             INSERT INTO sessions (authable_id, authable_type, token, created_at) VALUES \
             (1, 'Member', 'live', now() - interval '23 hours'), \
             (2, 'Member', 'expired', now() - interval '25 hours'), \
             (2, 'Other', 'other-type', now())",
        )
        .unwrap();
        conn
    }

    #[test]
    fn find_by_session_finds_the_member_of_a_live_session() {
        let mut conn = conn_with_a_member();
        let member = Member::authenticate("live", &mut conn).unwrap();
        assert_eq!((member.id, member.name.as_str()), (1, "Ada"));
    }

    #[test]
    fn find_by_session_refuses_unknown_expired_and_other_types_of_sessions() {
        let mut conn = conn_with_a_member();
        for token in ["unknown", "expired", "other-type"] {
            let result = Member::authenticate(token, &mut conn);
            assert!(
                matches!(result, Err(WebsnobError::Unauthorized)),
                "{token}: {result:?}"
            );
        }
    }

    #[test]
    fn find_by_session_reports_a_failing_database_rather_than_signing_out() {
        let mut conn = conn_with_a_member();
        let result = find_by_session::<Member>(&mut conn, "live", "no_such_table", 24);
        assert!(
            matches!(result, Err(WebsnobError::Internal { .. })),
            "{result:?}"
        );
    }
}
