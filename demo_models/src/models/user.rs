use chrono::{DateTime, Utc};
use diesel::pg::PgConnection;
use diesel::prelude::*;
use websnob::auth::{Authable, SessionAuthable};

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
    #[serde(skip_serializing)]
    pub session_epoch: i64,
}

impl Authable for User {
    const AUTHABLE_TYPE: &'static str = "User";

    fn authable_id(&self) -> i64 {
        self.id
    }
}

impl SessionAuthable for User {
    const TABLE: &'static str = "users";
    const PERSISTENT_COOKIE: bool = true;

    fn session_epoch(&self) -> i64 {
        self.session_epoch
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
