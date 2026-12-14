use websnob::error::{ConstraintList, ConstraintMapping};

pub type AppError = websnob::error::AppError<Constraints>;

pub struct Constraints;

impl ConstraintList for Constraints {
    const CONSTRAINTS: &'static [ConstraintMapping] = &[
        ("valid_until_gte_valid_since", "`Valid Until` must be greater than or equal to `Valid Since`", None),
        ("items_name_unique", "Name has already been taken", Some("name")),
        ("items_name_length", "Name must be at least 1 character", Some("name")),
        ("users_username_key", "Username has already been taken", Some("username")),
    ];
}
