pub mod app_info;
pub mod auth;
pub mod bcrypt;
pub mod clock;
pub mod date_ext;
pub mod db;
pub mod deserialize;
pub mod error;
pub mod file_attachments;
pub mod flash;
pub mod json_or_form;
pub mod middlewares;
pub mod monitoring_backend;
pub mod order_with;
pub mod paginate;
pub mod permissions;
pub mod resources;
pub mod schedule;
pub mod server;
pub mod spawn_blocking;
pub mod static_files;
pub mod storage_backend;
pub mod sync_association;
pub mod templates;
pub mod test_app;
pub mod translations;

pub use app_info::AppInfo;
pub use server::{WebsnobState, run};
pub use websnob_cli as secrets;
pub use websnob_macros::permit;
pub use {axum_extra, ctor, tera};

pub fn one() -> i64 {
    1
}
