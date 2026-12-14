use diesel::PgConnection;

use crate::models::{NewItem, NewUser};

/// The password of every user the seeds make.
pub const SEED_PASSWORD: &str = "password";

/// A user to sign in as (`admin` / `password`) and a few items to look at.
pub fn dev_seed(conn: &mut PgConnection) {
    let password_hash = websnob::bcrypt::hash(SEED_PASSWORD);
    NewUser {
        username: "admin",
        password_hash: &password_hash,
    }
    .create(conn)
    .expect("Failed to seed user");

    for name in ["Apple", "Banana", "Cherry"] {
        NewItem {
            name: name.into(),
            ..Default::default()
        }
        .create(conn)
        .expect("Failed to seed item");
    }
    println!("Seeded user `admin` with password `{SEED_PASSWORD}`.");
}
