//! Who may do what. Every handler behind `ensure_permissions_checked` calls one of these.

use diesel::pg::Pg;
use diesel::prelude::*;
use websnob::permissions::Permissions;

use crate::models::{Item, User};
use crate::schema::items;

pub struct Permit;

#[websnob::permit]
impl Permit {
    /// Items are shared, so every signed-in user may read and change every one; an app whose records have owners compares them here.
    pub fn item(_item: &Item, _auth: &User) -> Permissions {
        Permissions::new().allow("read", true).allow("write", true)
    }

    pub fn new_item(_auth: &User) -> Permissions {
        Permissions::new().allow("write", true)
    }
}

pub struct Permitted;

#[websnob::permit]
impl Permitted {
    /// The items a user may see, to start every list query from.
    pub fn items(_auth: &User) -> items::BoxedQuery<'static, Pg> {
        items::table.into_boxed()
    }
}
