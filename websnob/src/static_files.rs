//! Serving `/static`: the app's own static files, falling back to websnob's (`websnob.js`, `websnob-upload.js`).

use axum::http::{HeaderValue, Response, header};
use tower_http::services::ServeDir;
use tower_http::services::fs::ServeFileSystemResponseBody;
use tower_http::set_header::SetResponseHeader;

use crate::app_info::AppInfo;

/// websnob's own static files, on the machine that built the app.
pub const STATIC_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/static");

/// The app's static files, falling back to websnob's, from the folders [`roots`] picks for this build.
pub fn serve(app: &AppInfo) -> ServeDir<ServeDir> {
    // A release build away from a deploy, like `cargo test --release`, has no uploaded folders: it reads the source ones.
    let deployed = !cfg!(debug_assertions) && std::path::Path::new(DEPLOYED_FRAMEWORK_DIR).is_dir();
    let (app, framework) = roots(app.name, &app.static_dir(), deployed);
    serve_from(&app, &framework)
}

/// The `Cache-Control` of a file whose path changes with every deploy: it never changes, so browsers keep it for a year.
pub const IMMUTABLE: &str = "public, max-age=31536000, immutable";

type CacheIfFound = fn(&Response<ServeFileSystemResponseBody>) -> Option<HeaderValue>;

/// Like [`serve`], for `/static-<git hash>`, whose files browsers may cache for good: the next deploy serves them under a new path.
pub fn serve_immutable(app: &AppInfo) -> SetResponseHeader<ServeDir<ServeDir>, CacheIfFound> {
    immutable(serve(app))
}

fn immutable(service: ServeDir<ServeDir>) -> SetResponseHeader<ServeDir<ServeDir>, CacheIfFound> {
    SetResponseHeader::overriding(
        service,
        header::CACHE_CONTROL,
        _cache_if_found as CacheIfFound,
    )
}

// A missing file's 404 is left uncached, so a file added later isn't hidden for a year.
fn _cache_if_found(response: &Response<ServeFileSystemResponseBody>) -> Option<HeaderValue> {
    response
        .status()
        .is_success()
        .then(|| HeaderValue::from_static(IMMUTABLE))
}

/// Where a deploy uploads websnob's static files, next to the app's in `static/<app_name>`.
const DEPLOYED_FRAMEWORK_DIR: &str = "static/websnob";

/// A deployed release build reads the folders a deploy uploads; any other build reads the source folders.
fn roots(app_name: &str, app_static_dir: &str, deployed: bool) -> (String, String) {
    if deployed {
        (
            format!("static/{app_name}"),
            DEPLOYED_FRAMEWORK_DIR.to_string(),
        )
    } else {
        (app_static_dir.to_string(), STATIC_DIR.to_string())
    }
}

fn serve_from(app: &str, framework: &str) -> ServeDir<ServeDir> {
    ServeDir::new(app).fallback(ServeDir::new(framework))
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use tower::ServiceExt;

    use super::*;

    fn get(app_static_dir: &std::path::Path, path: &str) -> (StatusCode, String) {
        let service = serve_from(&app_static_dir.display().to_string(), STATIC_DIR);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let response = service
                .oneshot(Request::get(path).body(Body::empty()).unwrap())
                .await
                .unwrap();
            let status = response.status();
            let body = http_body_util::BodyExt::collect(response.into_body())
                .await
                .unwrap()
                .to_bytes();
            (status, String::from_utf8_lossy(&body).into_owned())
        })
    }

    fn app_static_dir(test: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("websnob_static_{test}_{}", std::process::id()));
        std::fs::create_dir_all(dir.join("vendor")).unwrap();
        std::fs::write(dir.join("app.js"), "app").unwrap();
        std::fs::write(dir.join("vendor/lib.js"), "lib").unwrap();
        dir
    }

    #[test]
    fn builds_away_from_a_deploy_serve_the_source_folders() {
        assert_eq!(
            roots("demo", "/src/demo/static", false),
            ("/src/demo/static".into(), STATIC_DIR.into())
        );
    }

    #[test]
    fn deployed_builds_serve_the_deployed_folders() {
        assert_eq!(
            roots("demo", "/src/demo/static", true),
            ("static/demo".into(), "static/websnob".into())
        );
    }

    #[test]
    fn serves_the_apps_files() {
        let dir = app_static_dir("app");
        assert_eq!(get(&dir, "/app.js"), (StatusCode::OK, "app".into()));
        assert_eq!(get(&dir, "/vendor/lib.js"), (StatusCode::OK, "lib".into()));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn falls_back_to_websnobs_files() {
        let dir = app_static_dir("fallback");
        for file in ["websnob.js", "websnob-upload.js"] {
            let expected = std::fs::read_to_string(format!("{STATIC_DIR}/{file}")).unwrap();
            assert_eq!(
                get(&dir, &format!("/{file}")),
                (StatusCode::OK, expected),
                "{file}"
            );
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    fn cache_control(dir: &std::path::Path, path: &str, hashed: bool) -> Option<String> {
        let plain = serve_from(&dir.display().to_string(), STATIC_DIR);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let request = Request::get(path).body(Body::empty()).unwrap();
            let response = if hashed {
                immutable(plain).oneshot(request).await.unwrap()
            } else {
                plain.oneshot(request).await.unwrap()
            };
            response
                .headers()
                .get(axum::http::header::CACHE_CONTROL)
                .map(|v| v.to_str().unwrap().to_string())
        })
    }

    #[test]
    fn hashed_files_are_cached_for_good() {
        let dir = app_static_dir("hashed");
        assert_eq!(
            cache_control(&dir, "/app.js", true).as_deref(),
            Some(IMMUTABLE)
        );
        assert_eq!(
            cache_control(&dir, "/websnob.js", true).as_deref(),
            Some(IMMUTABLE)
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn missing_hashed_files_and_unhashed_files_are_not_cached() {
        let dir = app_static_dir("unhashed");
        assert_eq!(cache_control(&dir, "/no-such-file.js", true), None);
        assert_eq!(cache_control(&dir, "/app.js", false), None);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_file_in_neither_folder_is_not_found() {
        let dir = app_static_dir("missing");
        assert_eq!(get(&dir, "/no-such-file.js").0, StatusCode::NOT_FOUND);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
