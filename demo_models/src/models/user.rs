use chrono::{DateTime, Utc};
use diesel::pg::PgConnection;
use diesel::prelude::*;
use websnob::auth::Authable;
use websnob::error::WebsnobError;

use crate::schema::users;

#[derive(Queryable, QueryableByName, Selectable, Clone, serde::Serialize)]
#[diesel(table_name = crate::schema::users)]
#[diesel(check_for_backend(diesel::pg::Pg))]
pub struct User {
    pub id: i64,
    pub username: String,
    #[serde(skip_serializing)]
    pub password_hash: String,
    pub created_at: DateTime<Utc>,
}

impl Authable for User {
    const AUTHABLE_TYPE: &'static str = "User";
    const COOKIE_MAX_AGE_HOURS: Option<i64> = Some(super::SESSION_MAX_AGE_HOURS);

    fn authable_id(&self) -> i64 {
        self.id
    }

    fn authenticate(token: &str, conn: &mut PgConnection) -> Result<Self, WebsnobError> {
        websnob::auth::find_by_session(conn, token, "users", super::SESSION_MAX_AGE_HOURS)
    }
}

#[derive(Insertable)]
#[diesel(table_name = crate::schema::users)]
pub struct NewUser<'a> {
    pub username: &'a str,
    pub password_hash: &'a str,
}

impl NewUser<'_> {
    pub fn create(self, conn: &mut PgConnection) -> QueryResult<User> {
        diesel::insert_into(users::table)
            .values(&self)
            .returning(User::as_returning())
            .get_result(conn)
    }
}
