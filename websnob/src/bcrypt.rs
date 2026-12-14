#[cfg(debug_assertions)]
const BCRYPT_COST: u32 = 4;
#[cfg(not(debug_assertions))]
const BCRYPT_COST: u32 = bcrypt::DEFAULT_COST;

pub fn hash(password: &str) -> String {
    bcrypt::hash(password, BCRYPT_COST).expect("Failed to hash password")
}

pub fn verify(password: &str, hash: &str) -> bool {
    bcrypt::verify(password, hash).unwrap_or(false)
}
