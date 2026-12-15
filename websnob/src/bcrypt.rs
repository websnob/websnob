use std::sync::LazyLock;

#[cfg(debug_assertions)]
const BCRYPT_COST: u32 = 4;
#[cfg(not(debug_assertions))]
const BCRYPT_COST: u32 = bcrypt::DEFAULT_COST;

// A hash of nothing anyone types, at the same cost as real ones, for `verify_user`.
static DUMMY_HASH: LazyLock<String> = LazyLock::new(|| hash("websnob dummy password"));

pub fn hash(password: &str) -> String {
    bcrypt::hash(password, BCRYPT_COST).expect("Failed to hash password")
}

pub fn verify(password: &str, hash: &str) -> bool {
    bcrypt::verify(password, hash).unwrap_or(false)
}

/// Checks a sign-in attempt against the user's hash, or `None` when there is no such user.
/// An unknown user costs the same bcrypt work as a known one, so response times don't reveal
/// which usernames exist.
pub fn verify_user(password: &str, hash: Option<&str>) -> bool {
    match hash {
        Some(hash) => verify(password, hash),
        None => {
            verify(password, &DUMMY_HASH);
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_verify_user() {
        let hashed = hash("secret");
        assert!(verify_user("secret", Some(&hashed)));
        assert!(!verify_user("wrong", Some(&hashed)));
        assert!(!verify_user("secret", None));
        assert!(!verify_user("websnob dummy password", None));
    }
}
