use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, LazyLock, Mutex};

use axum::extract::{FromRef, FromRequestParts, OriginalUri};
use axum::http::StatusCode;
use axum::http::request::Parts;
use axum::response::{Html, IntoResponse, Response};
use include_dir::Dir;
use regex::Regex;
use serde::Serialize;
use tera::{Context, Tera, Value};

use crate::app_info::AppInfo;
use crate::translations::Translations;

static RE_TRANS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[\[\s*(.*?)\s*\]\]").unwrap());

fn preprocess_template(src: &str) -> String {
    RE_TRANS
        .replace_all(src, r#"{{ t["$1"] | default(value="$1") }}"#)
        .into_owned()
}

/// Build a Tera instance whose loading strategy matches the build profile:
/// - debug builds  → templates read from `views/` on disk (no recompile needed on change)
/// - release builds → templates embedded in the binary at compile time

fn build_live_tera(views_dir: &str) -> tera::Result<Tera> {
    let mut tera = Tera::default();
    let dir = Path::new(views_dir);
    let templates: Vec<(String, String)> = walkdir::WalkDir::new(dir)
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| e.path().extension().is_some_and(|ext| ext == "html"))
        .map(|entry| {
            let path = entry.path();
            let name = path
                .strip_prefix(dir)
                .unwrap()
                .to_str()
                .unwrap_or_else(|| panic!("template path is not valid UTF-8"))
                .to_string();
            let src = std::fs::read_to_string(path)
                .unwrap_or_else(|_| panic!("failed to read template {name}"));
            (name, preprocess_template(&src))
        })
        .collect();
    let templates_ref: Vec<(&str, &str)> = templates
        .iter()
        .map(|(n, s)| (n.as_str(), s.as_str()))
        .collect();
    tera.add_raw_templates(templates_ref)?;

    Ok(tera)
}

fn build_embedded_tera(dir: &Dir) -> Tera {
    let mut tera = Tera::default();
    let templates: Vec<(&str, String)> = dir
        .find("**/*.html")
        .expect("invalid glob pattern")
        .filter_map(|entry| entry.as_file())
        .map(|file| {
            let name = file
                .path()
                .to_str()
                .unwrap_or_else(|| panic!("template path is not valid UTF-8"));
            let src = file
                .contents_utf8()
                .unwrap_or_else(|| panic!("template {name} is not valid UTF-8"));
            (name, preprocess_template(src))
        })
        .collect();
    let templates_ref: Vec<(&str, &str)> =
        templates.iter().map(|(n, s)| (*n, s.as_str())).collect();
    tera.add_raw_templates(templates_ref)
        .expect("failed to load embedded templates");

    tera
}

/// Wrapper around Tera that reloads templates from disk on every render in
/// debug builds, so view changes are picked up without restarting the server.
struct LiveTera {
    tera: Tera,
    views_dir: String,
    translations_dir: String,
}

#[derive(Clone)]
enum TeraInner {
    LiveReloaded(Arc<Mutex<LiveTera>>),
    Embedded(Arc<Tera>),
}

// The causes under a Tera error, one per line: the error itself only names the template.
fn _error_chain(error: &tera::Error) -> String {
    let mut chain = Vec::new();
    let mut source = std::error::Error::source(error);
    while let Some(e) = source {
        chain.push(e.to_string().trim().to_string());
        source = e.source();
    }
    chain.join("\n")
}

#[derive(Clone)]
pub struct Templates {
    tera: TeraInner,
    pub translations: Arc<Translations>,
    pub global_context: HashMap<String, Value>,
}

impl Templates {
    /// The app's templates: read from disk on every render in debug builds, embedded in release builds.
    pub fn load(app: &AppInfo) -> Self {
        let templates = if cfg!(debug_assertions) {
            Self::live_reloaded(
                &format!("{}/views", app.manifest_dir),
                &format!("{}/translations", app.manifest_dir),
            )
        } else {
            Self::embedded(app.views, app.translations)
        };
        templates._with_app_globals(app)
    }

    /// The app's templates, always embedded: what tests use, so no render reads the disk.
    pub fn load_embedded(app: &AppInfo) -> Self {
        Self::embedded(app.views, app.translations)._with_app_globals(app)
    }

    // Variables set here never change, so every page sees the same value.
    fn _with_app_globals(mut self, app: &AppInfo) -> Self {
        self.global_context
            .insert("app_name".into(), app.display_name.into());
        self.global_context
            .insert("git_hash_suffix".into(), app.git_hash_suffix().into());
        self
    }

    pub fn embedded(views: &Dir, translations: &Dir) -> Self {
        Self {
            tera: TeraInner::Embedded(Arc::new(build_embedded_tera(views))),
            translations: Arc::new(Translations::from_dir(translations)),
            global_context: HashMap::new(),
        }
    }

    pub fn live_reloaded(views_dir: &str, translations_dir: &str) -> Self {
        Self {
            tera: TeraInner::LiveReloaded(Arc::new(Mutex::new(LiveTera {
                tera: Tera::default(),
                views_dir: views_dir.to_string(),
                translations_dir: translations_dir.to_string(),
            }))),
            translations: Arc::new(Translations::from_dir_path(translations_dir)),
            global_context: HashMap::new(),
        }
    }

    pub fn html(&self, name: &str, data: impl Serialize) -> Response {
        let mut ctx = Context::new();
        for (key, value) in &self.global_context {
            ctx.insert(key, value);
        }

        match tera::to_value(&data).expect("Failed to serialize template data") {
            Value::Null => {}
            Value::Object(map) => {
                for (key, value) in map {
                    ctx.insert(&key, &value);
                }
            }
            _ => panic!("Template data must serialize to an object or null"),
        };

        let lang = ctx.get("language").and_then(|v| v.as_str()).unwrap_or("en");

        let translations = match &self.tera {
            TeraInner::LiveReloaded(live) => {
                let live = live.lock().unwrap();
                let t = Translations::from_dir_path(&live.translations_dir);
                t.get(lang).cloned().unwrap_or_default()
            }
            TeraInner::Embedded(_) => self.translations.get(lang).cloned().unwrap_or_default(),
        };
        ctx.insert("t", &translations);

        match self.render_tera_template(name, &ctx) {
            Ok(html) => Html(html).into_response(),
            // The error page shows every template variable, so only development builds may see it.
            Err(error) if cfg!(debug_assertions) => {
                tracing::error!(template = name, "Template failed to render: {error}");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Html(self.render_tera_error(error, &ctx)),
                )
                    .into_response()
            }
            Err(error) => crate::error::WebsnobError::Internal {
                msg: format!("Template {name} failed to render: {}", _error_chain(&error)),
                hint: None,
                backtrace: std::backtrace::Backtrace::capture(),
            }
            .into_response(),
        }
    }

    fn render_tera_error(&self, error: tera::Error, ctx: &Context) -> String {
        let source = _error_chain(&error);

        format!(
            "<body style='display: flex; flex-direction: column; align-items: center;'><h1>{error}</h1><pre style='max-width: 800px; white-space: pre-wrap; word-break: break-word;'>{source}</pre><h5>Context:</h5><pre style='background-color: #fff9c4; max-height: 250px; overflow: auto; max-width: 800px; white-space: pre-wrap; word-break: break-word;'>{ctx:#?}</pre></body>",
            error = error,
            source = source
        )
    }

    fn render_tera_template(&self, name: &str, ctx: &Context) -> tera::Result<String> {
        match &self.tera {
            TeraInner::LiveReloaded(live) => {
                let mut live = live.lock().unwrap();
                live.tera = build_live_tera(&live.views_dir)?;
                live.tera.render(name, ctx)
            }
            TeraInner::Embedded(tera) => tera.render(name, ctx),
        }
    }
}

/// Adds an app's own per-request variables to every template, e.g. the signed-in user.
pub trait TemplateContext {
    /// Runs after websnob has set its variables, so an app can also override them (e.g. `language`).
    fn template_context(&self, _parts: &Parts, _context: &mut HashMap<String, Value>) {}
}

/// Every template sees `base_path`, `page_query`, `flash` and `language`, then what the app's [`TemplateContext`] adds.
impl<S> FromRequestParts<S> for Templates
where
    Templates: FromRef<S>,
    S: TemplateContext + Send + Sync,
{
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let mut templates = Templates::from_ref(state);
        _insert_request_context(parts, &mut templates.global_context);
        state.template_context(parts, &mut templates.global_context);
        Ok(templates)
    }
}

fn _insert_request_context(parts: &Parts, context: &mut HashMap<String, Value>) {
    // Behind `nest`, the path the browser asked for, not the one left after the prefix.
    let uri = parts
        .extensions
        .get::<OriginalUri>()
        .map_or(&parts.uri, |original| &original.0);
    context.insert("base_path".into(), uri.path().into());
    context.insert(
        "page_query".into(),
        crate::paginate::query_without_page(uri.query()).into(),
    );
    context.insert(
        "flash".into(),
        tera::to_value(crate::flash::read(&parts.headers)).unwrap(),
    );
    context.insert("language".into(), "en".into());
}

#[cfg(test)]
mod tests {
    use axum::http::StatusCode;

    use super::Templates;

    // A views folder with one good and one broken template, and an empty translations folder.
    fn templates(test: &str) -> (Templates, std::path::PathBuf) {
        let dir =
            std::env::temp_dir().join(format!("websnob_templates_{test}_{}", std::process::id()));
        std::fs::create_dir_all(dir.join("views")).unwrap();
        std::fs::create_dir_all(dir.join("translations")).unwrap();
        std::fs::write(
            dir.join("views/good.html"),
            "<p>[[ Hello ]], {{ name }}</p>",
        )
        .unwrap();
        std::fs::write(dir.join("views/broken.html"), "<p>{{ missing.field }}</p>").unwrap();
        let views = dir.join("views").display().to_string();
        let translations = dir.join("translations").display().to_string();
        (Templates::live_reloaded(&views, &translations), dir)
    }

    fn body(response: axum::response::Response) -> String {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let bytes = runtime
            .block_on(axum::body::to_bytes(response.into_body(), usize::MAX))
            .unwrap();
        String::from_utf8(bytes.to_vec()).unwrap()
    }

    #[test]
    fn renders_a_template_with_its_data_and_untranslated_text() {
        let (templates, dir) = templates("good");
        let response = templates.html("good.html", serde_json::json!({ "name": "Ada" }));
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(body(response), "<p>Hello, Ada</p>");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[derive(Clone)]
    struct State(Templates);

    impl axum::extract::FromRef<State> for Templates {
        fn from_ref(state: &State) -> Templates {
            state.0.clone()
        }
    }

    impl super::TemplateContext for State {
        fn template_context(
            &self,
            parts: &axum::http::request::Parts,
            context: &mut super::HashMap<String, super::Value>,
        ) {
            context.insert("method".into(), parts.method.as_str().into());
            context.insert("language".into(), "nb".into());
        }
    }

    #[test]
    fn every_template_sees_the_request_context_and_what_the_app_adds() {
        use axum::extract::FromRequestParts;

        let (mut templates, dir) = templates("context");
        std::fs::write(
            dir.join("views/context.html"),
            "{{ base_path }}|{{ page_query }}|{{ flash.0.message }}|{{ language }}|{{ method }}|{{ app_name }}",
        )
        .unwrap();
        templates
            .global_context
            .insert("app_name".into(), "Demo".into());
        let request = axum::http::Request::get("/items?search=ap&page=2")
            .header("cookie", r#"_flash=[{"kind":"success","message":"Saved"}]"#)
            .body(())
            .unwrap();
        let (mut parts, ()) = request.into_parts();

        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let extracted = runtime
            .block_on(Templates::from_request_parts(&mut parts, &State(templates)))
            .unwrap();

        let response = extracted.html("context.html", ());
        assert_eq!(
            body(response),
            "&#x2F;items|search=ap&amp;|Saved|nb|GET|Demo"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_template_that_fails_to_render_is_a_500() {
        let (templates, dir) = templates("broken");
        let response = templates.html("broken.html", serde_json::json!({ "secret": "s3cret" }));
        assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
        // Development builds show the variables, to debug with; release builds never do.
        assert_eq!(body(response).contains("s3cret"), cfg!(debug_assertions));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
