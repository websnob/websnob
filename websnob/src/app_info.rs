//! What websnob needs to know about the app, filled in by the app since only its own crate can expand `env!` and `include_dir!`.

use include_dir::Dir;

/// The app's compile-time facts: each app defines one `pub static APP: AppInfo` in its `lib.rs`.
pub struct AppInfo {
    /// The package name, `env!("CARGO_PKG_NAME")`: deploys upload the static files to `static/<name>`.
    pub name: &'static str,
    /// The name shown to people, as `app_name` in templates.
    pub display_name: &'static str,
    /// `env!("CARGO_MANIFEST_DIR")`: where debug builds read views, translations and static files from.
    pub manifest_dir: &'static str,
    /// `env!("GIT_HASH")`, set by `websnob_build::git_hash()` in the app's `build.rs`.
    pub git_hash: &'static str,
    /// The `views/` folder, embedded for release builds.
    pub views: &'static Dir<'static>,
    /// The `translations/` folder, embedded for release builds.
    pub translations: &'static Dir<'static>,
    /// The page `default_middleware` renders for error responses.
    pub error_page: &'static str,
}

impl AppInfo {
    /// What release builds append to `/static`, so a deploy is never stuck with cached files; empty while developing.
    pub fn git_hash_suffix(&self) -> String {
        _git_hash_suffix(self.git_hash, cfg!(debug_assertions))
    }

    /// The app's own static files on the machine that built it.
    pub fn static_dir(&self) -> String {
        format!("{}/static", self.manifest_dir)
    }

    /// The path the static files are also served under for good caching: `/static-<git hash>`.
    pub fn immutable_static_path(&self) -> String {
        format!("/static-{}", self.git_hash)
    }
}

fn _git_hash_suffix(git_hash: &str, debug: bool) -> String {
    if debug {
        String::new()
    } else {
        format!("-{git_hash}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    static EMPTY: Dir = Dir::new("", &[]);
    static APP: AppInfo = AppInfo {
        name: "demo",
        display_name: "Demo",
        manifest_dir: "/src/demo",
        git_hash: "abc123",
        views: &EMPTY,
        translations: &EMPTY,
        error_page: "",
    };

    #[test]
    fn git_hash_suffix_is_empty_while_developing() {
        assert_eq!(_git_hash_suffix("abc123", true), "");
    }

    #[test]
    fn git_hash_suffix_names_the_commit_in_release_builds() {
        assert_eq!(_git_hash_suffix("abc123", false), "-abc123");
    }

    #[test]
    fn static_dir_is_in_the_crate() {
        assert_eq!(APP.static_dir(), "/src/demo/static");
    }

    #[test]
    fn immutable_static_path_names_the_commit() {
        assert_eq!(APP.immutable_static_path(), "/static-abc123");
    }
}
