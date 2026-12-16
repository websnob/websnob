use diesel::PgConnection;
use diesel::prelude::*;
use websnob::session::SignIn;
use websnob::test_app::TestConfigTrait;

use crate::app_state::AppState;
use crate::models::{NewUser, User};
use crate::schema::users;
use crate::seeds::SEED_PASSWORD;

pub struct TestConfig;

impl TestConfigTrait for TestConfig {
    type State = AppState;

    /// One user per test slot, `user-<index>` with password `password`, whom `app.login("user")` signs in.
    fn seed(conn: &mut PgConnection, index: usize) {
        let password_hash = websnob::bcrypt::hash(SEED_PASSWORD);
        NewUser {
            username: &format!("user-{index}"),
            password_hash: &password_hash,
        }
        .create(conn)
        .expect("Failed to seed test user");
    }

    fn sign_in(conn: &mut PgConnection, index: usize, name: &str) -> SignIn {
        assert_eq!(name, "user", "the test seed has only `user`");
        let username = format!("user-{index}");
        SignIn::of(&users::table.filter(users::username.eq(username)).select(User::as_select()).first(conn).unwrap())
    }
}

pub type TestApp = websnob::test_app::TestApp<TestConfig>;

#[websnob::ctor::ctor(crate_path = ::websnob::ctor)]
fn init_test_pool() {
    TestApp::init();
}

/// The user `app.login("user")` signs in as.
pub fn user(app: &mut TestApp) -> User {
    let username = format!("user-{}", app.index);
    users::table.filter(users::username.eq(username)).select(User::as_select()).first(&mut *app.conn()).unwrap()
}

/// A user no test signs in as, to own the records the signed-in user must not reach.
pub fn other_user(app: &mut TestApp) -> User {
    let username = format!("other-{}", rand::random::<u64>());
    NewUser {
        username: &username,
        password_hash: "",
    }
    .create(&mut app.conn())
    .unwrap()
}
