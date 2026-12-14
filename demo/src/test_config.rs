use diesel::PgConnection;
use diesel::prelude::*;
use websnob::auth::Authable;
use websnob::test_app::TestConfigTrait;

use crate::app_state::AppState;
use crate::models::{NewSession, NewUser, User};
use crate::schema::sessions;
use crate::seeds::SEED_PASSWORD;

pub struct TestConfig;

impl TestConfigTrait for TestConfig {
    type State = AppState;

    /// One user per test slot, `user-<index>` with password `password`, whom `app.login("user")` signs in.
    fn seed(conn: &mut PgConnection, index: usize) {
        let password_hash = websnob::bcrypt::hash(SEED_PASSWORD);
        let user = NewUser {
            username: &format!("user-{index}"),
            password_hash: &password_hash,
        }
        .create(conn)
        .expect("Failed to seed test user");
        diesel::insert_into(sessions::table)
            .values(&NewSession {
                authable_id: user.id,
                authable_type: User::AUTHABLE_TYPE,
                token: &format!("user-token-{index}"),
            })
            .execute(conn)
            .expect("Failed to seed test session");
    }
}

pub type TestApp = websnob::test_app::TestApp<TestConfig>;

#[websnob::ctor::ctor(crate_path = ::websnob::ctor)]
fn init_test_pool() {
    TestApp::init();
}
