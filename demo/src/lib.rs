//! The Demo web app: its modules, and APP, what websnob knows about it at compile time.

pub mod app_error;
pub mod app_state;
pub mod handlers;
pub mod router;
pub mod seeds;
pub mod templates;

pub use demo_models::{models, permissions, schema};

#[cfg(test)]
pub mod test_config;

pub trait OrderWith<'a> {
    type Output;
    fn order_with(self, sort: &str, desc: bool) -> Self::Output;
}

use include_dir::include_dir;
pub static APP: websnob::AppInfo = websnob::AppInfo {
    name: env!("CARGO_PKG_NAME"),
    display_name: "Demo",
    manifest_dir: env!("CARGO_MANIFEST_DIR"),
    git_hash: env!("GIT_HASH"),
    views: &include_dir!("$CARGO_MANIFEST_DIR/views"),
    translations: &include_dir!("$CARGO_MANIFEST_DIR/translations"),
    error_page: include_str!("../views/error.html"),
};
