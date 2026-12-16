use std::backtrace::Backtrace;
use std::ops::Deref;

use axum::extract::{FromRequestParts, Request};
use axum::http::request::Parts;
use diesel::pg::{Pg, PgConnection};
use diesel::prelude::*;

use crate::error::WebsnobError;
use crate::monitoring_backend;
use crate::permissions::{Permittable, Verb, mark_checked};
use crate::session::{Session, SignIn};

/// An account a request can be made as: what monitoring reports and permissions check.
pub trait Authable: Clone + Send + Sync + 'static {
    const AUTHABLE_TYPE: &'static str;

    /// The primary key, which monitoring reports and a session's sign-in points at.
    fn authable_id(&self) -> i64;

    /// Fails with a 403 unless this account may do `verb` to `model`, by the app's `permit_model!` rules.
    fn permit_verb<M: Permittable<Self>>(&self, model: &M, verb: Verb) -> Result<(), WebsnobError> {
        model.permit(verb, self)
    }

    /// Whether this account may do `verb` to `model`, to show or hide a button; asking doesn't count as the request's permission check.
    fn can<M: Permittable<Self>>(&self, model: &M, verb: Verb) -> bool {
        model.allows(verb, self)
    }

    /// Fails with a 403 unless this account may do `verb` to every one of `models`; an empty list passes.
    fn permits_verb<M: Permittable<Self>>(
        &self,
        models: &[M],
        verb: Verb,
    ) -> Result<(), WebsnobError> {
        mark_checked();
        models.iter().try_for_each(|model| model.permit(verb, self))
    }
}

/// An account that signs in to the session cookie (`identify_session`, `authenticate_session`).
pub trait SessionAuthable: Authable + QueryableByName<Pg> {
    /// The accounts' table, with an `id` and a `session_epoch BIGINT NOT NULL DEFAULT 0` column.
    const TABLE: &'static str;

    /// How long a sign-in lasts.
    const SESSION_MAX_AGE_HOURS: i64 = 24;

    /// Whether the cookie outlives the browser session, until the sign-in expires.
    const PERSISTENT_COOKIE: bool = false;

    /// Where `authenticate_session` sends a signed-out browser: this account type's sign-in page.
    const SIGN_IN_PATH: &'static str = "/session/new";

    /// The `session_epoch` column: a session signed in at another epoch is signed out.
    fn session_epoch(&self) -> i64;

    /// The account `sign_in` names, unless its epoch has moved on since; type and expiry are checked by `from_session`.
    fn find_signed_in(sign_in: &SignIn, conn: &mut PgConnection) -> Result<Self, WebsnobError> {
        use diesel::sql_types::BigInt;
        diesel::sql_query(format!(
            "SELECT * FROM \"{}\" WHERE id = $1 AND session_epoch = $2",
            Self::TABLE
        ))
        .bind::<BigInt, _>(sign_in.authable_id)
        .bind::<BigInt, _>(sign_in.session_epoch)
        .get_result(conn)
        .map_err(|error| match error {
            diesel::result::Error::NotFound => WebsnobError::Unauthorized,
            // A database that fails is not a signed-out user.
            error => WebsnobError::from_diesel(error, &[]),
        })
    }

    /// The account the session is signed in as, or `Unauthorized`.
    fn from_session(session: &Session, conn: &mut PgConnection) -> Result<Self, WebsnobError> {
        let sign_in = session
            .signed_in()
            .filter(|sign_in| sign_in.is_live_for::<Self>())
            .ok_or(WebsnobError::Unauthorized)?;
        Self::find_signed_in(&sign_in, conn)
    }

    /// Signs the account out everywhere, by moving its `session_epoch` past every cookie's.
    fn end_sessions(conn: &mut PgConnection, id: i64) -> QueryResult<usize> {
        diesel::sql_query(format!(
            "UPDATE \"{}\" SET session_epoch = session_epoch + 1 WHERE id = $1",
            Self::TABLE
        ))
        .bind::<diesel::sql_types::BigInt, _>(id)
        .execute(conn)
    }
}

/// An account that authenticates with an `Authorization: Bearer` token (`authenticate_bearer`).
pub trait BearerAuthable: Authable {
    fn authenticate(token: &str, conn: &mut PgConnection) -> Result<Self, WebsnobError>;
}

/// Marks everything monitoring records for the rest of the request with who made it, so an
/// issue shows how many users it affects and can be searched by user.
pub(crate) fn monitor_user<T: Authable>(authable: &T, req: &mut Request) {
    let monitored_user =
        monitoring_backend::monitored_user(T::AUTHABLE_TYPE, authable.authable_id());
    req.extensions_mut().insert(monitored_user);
}

/// The signed-in account, with the verb of the resource route the request came through, if it did.
pub struct Auth<T: Authable>(pub T, Option<Verb>);

impl<T: Authable> Auth<T> {
    /// `permit_verb` with the verb of the resource route the request came through.
    pub fn permit<M: Permittable<T>>(&self, model: &M) -> Result<(), WebsnobError> {
        self.0.permit_verb(model, self.verb()?)
    }

    /// `permits_verb` with the verb of the resource route the request came through.
    pub fn permits<M: Permittable<T>>(&self, models: &[M]) -> Result<(), WebsnobError> {
        self.0.permits_verb(models, self.verb()?)
    }

    fn verb(&self) -> Result<Verb, WebsnobError> {
        self.1.ok_or_else(|| WebsnobError::Internal {
            msg:
                "This route has no verb: only routes added with `resources` or `resource` carry one"
                    .into(),
            hint: Some("Call `permit_verb` or `permits_verb` with the verb instead.".into()),
            backtrace: Backtrace::force_capture(),
        })
    }
}

impl<T: Authable> Deref for Auth<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.0
    }
}

impl<S: Send + Sync, T: Authable> FromRequestParts<S> for Auth<T> {
    type Rejection = WebsnobError;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        let verb = parts.extensions.get::<Verb>().copied();
        parts
            .extensions
            .get::<T>()
            .cloned()
            .map(|authable| Auth(authable, verb))
            .ok_or(WebsnobError::Unauthorized)
    }
}

pub fn generate_token() -> String {
    use rand::Rng;
    let bytes: [u8; 32] = rand::rng().random();
    hex::encode(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Debug, diesel::QueryableByName)]
    struct Member {
        #[diesel(sql_type = diesel::sql_types::BigInt)]
        id: i64,
        #[diesel(sql_type = diesel::sql_types::Text)]
        name: String,
        #[diesel(sql_type = diesel::sql_types::BigInt)]
        session_epoch: i64,
    }

    impl Authable for Member {
        const AUTHABLE_TYPE: &'static str = "Member";
        fn authable_id(&self) -> i64 {
            self.id
        }
    }

    impl SessionAuthable for Member {
        const TABLE: &'static str = "members";
        fn session_epoch(&self) -> i64 {
            self.session_epoch
        }
    }

    // A connection whose members are a temporary table, gone when the test transaction rolls back.
    fn conn_with_members() -> PgConnection {
        use diesel::connection::SimpleConnection;
        crate::secrets::set_env(crate::secrets::Env::Test);
        let database = crate::db::database();
        crate::db::find_or_create_database(&database);
        let mut conn = PgConnection::establish(&database.connection_string()).unwrap();
        conn.begin_test_transaction().unwrap();
        conn.batch_execute(
            "CREATE TEMP TABLE members (id BIGINT PRIMARY KEY, name TEXT NOT NULL, session_epoch BIGINT NOT NULL DEFAULT 0); \
             INSERT INTO members (id, name) VALUES (1, 'Ada'), (2, 'Bob')",
        )
        .unwrap();
        conn
    }

    fn member(conn: &mut PgConnection, id: i64) -> Member {
        diesel::sql_query("SELECT * FROM members WHERE id = $1")
            .bind::<diesel::sql_types::BigInt, _>(id)
            .get_result(conn)
            .unwrap()
    }

    fn session_of(sign_in: SignIn) -> Session {
        let mut headers = axum::http::HeaderMap::new();
        let cookie = format!("session={}", crate::session::cookie_value(sign_in));
        headers.insert(axum::http::header::COOKIE, cookie.parse().unwrap());
        Session::from_headers(&headers)
    }

    #[test]
    fn test_from_session_finds_the_signed_in_member() {
        let mut conn = conn_with_members();
        let ada = member(&mut conn, 1);
        let found = Member::from_session(&session_of(SignIn::of(&ada)), &mut conn).unwrap();
        assert_eq!((found.id, found.name.as_str()), (1, "Ada"));
    }

    #[test]
    fn test_from_session_refuses_expired_other_types_and_old_epochs() {
        let mut conn = conn_with_members();
        let ada = member(&mut conn, 1);
        let expired = SignIn {
            expires_at: crate::clock::now() - chrono::Duration::seconds(1),
            ..SignIn::of(&ada)
        };
        let other_type = SignIn {
            authable_type: "Other".into(),
            ..SignIn::of(&ada)
        };
        let live = SignIn::of(&ada);
        Member::end_sessions(&mut conn, ada.id).unwrap();
        for (name, sign_in) in [
            ("expired", expired),
            ("other type", other_type),
            ("old epoch", live),
        ] {
            let result = Member::from_session(&session_of(sign_in), &mut conn);
            assert!(
                matches!(result, Err(WebsnobError::Unauthorized)),
                "{name}: {result:?}"
            );
        }
        let fresh = member(&mut conn, 1);
        assert!(Member::from_session(&session_of(SignIn::of(&fresh)), &mut conn).is_ok());
    }

    #[test]
    fn test_ending_sessions_leaves_other_members_signed_in() {
        let mut conn = conn_with_members();
        let bob = member(&mut conn, 2);
        Member::end_sessions(&mut conn, 1).unwrap();
        assert!(Member::from_session(&session_of(SignIn::of(&bob)), &mut conn).is_ok());
    }

    #[test]
    fn test_signing_out_ends_every_session_of_the_member() {
        let mut conn = conn_with_members();
        let ada = member(&mut conn, 1);
        let this_browser = session_of(SignIn::of(&ada));
        let other_browser = session_of(SignIn::of(&ada));
        this_browser.sign_out::<Member>(&mut conn).unwrap();
        assert_eq!(this_browser.signed_in(), None);
        assert!(Member::from_session(&other_browser, &mut conn).is_err());
    }

    #[test]
    fn test_a_failing_database_is_reported_rather_than_signing_out() {
        let mut conn = conn_with_members();
        #[derive(Clone, Debug, diesel::QueryableByName)]
        struct Ghost {
            #[diesel(sql_type = diesel::sql_types::BigInt)]
            id: i64,
        }
        impl Authable for Ghost {
            const AUTHABLE_TYPE: &'static str = "Ghost";
            fn authable_id(&self) -> i64 {
                self.id
            }
        }
        impl SessionAuthable for Ghost {
            const TABLE: &'static str = "no_such_table";
            fn session_epoch(&self) -> i64 {
                0
            }
        }
        let result = Ghost::from_session(&session_of(SignIn::of(&Ghost { id: 1 })), &mut conn);
        assert!(
            matches!(result, Err(WebsnobError::Internal { .. })),
            "{result:?}"
        );
    }
}
