//! Who may do what. Every handler behind `ensure_permissions_checked` calls one of these.

use websnob::permissions::Allow::*;

use crate::models::{Item, NewItem, User};

websnob::permit_model! {
    (auth: &User) {
        // Items are shared, so every signed-in user may read and change every one.
        Item(_) => [All],
        NewItem(_) => [Create],
    }
}
