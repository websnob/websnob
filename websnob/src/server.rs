//! Starting the app: what every app's `main` did, from tracing to serving on port 3000.

use axum::Router;
use tracing_subscriber::prelude::*;

use crate::app_info::AppInfo;
use crate::db::ConnSource;
use crate::templates::Templates;

/// The app's state: how websnob builds it, for the server and for tests, and the router it serves.
pub trait WebsnobState: Clone + Send + Sync + 'static {
    /// The app's [`AppInfo`], `&crate::APP`.
    const APP: &'static AppInfo;

    /// The log filter when `RUST_LOG` is unset.
    const LOG_FILTER: &'static str = "info";

    /// The state from websnob's pieces: a pooled connection source in the server, a test slot in tests.
    fn new(conn: ConnSource, templates: Templates) -> Self;

    /// The app's router, with `default_middleware` for `domain`.
    fn router(self, domain: &'static str) -> Router;

    /// Work the server does once before serving, such as starting scheduled jobs.
    fn before_serve(&self, _connection_string: &str) {}
}

/// Serves the app on port 3000 for the `DOMAIN` in its secrets, creating its database if needed (and, in debug builds, loading schema.sql into it).
pub fn run<S: WebsnobState>() {
    let _monitoring = crate::monitoring_backend::init(S::APP.git_hash);
    tracing_subscriber::registry()
        .with(tracing_subscriber::fmt::layer().with_filter(_log_filter(S::LOG_FILTER)))
        .with(crate::monitoring_backend::tracing_layer())
        .init();

    let runtime = tokio::runtime::Runtime::new().expect("failed to start the tokio runtime");
    runtime.block_on(_serve::<S>());
}

async fn _serve<S: WebsnobState>() {
    let domain: &'static str = crate::secrets::get("DOMAIN").leak();
    let database = crate::db::database();
    crate::db::find_or_create_database(&database);
    let connection_string = database.connection_string();
    if cfg!(debug_assertions) {
        let models = std::path::Path::new(S::APP.manifest_dir)
            .with_file_name(format!("{}_models", S::APP.name));
        let schema = models.join("src/schema.sql");
        crate::db::load_schema_if_empty(&connection_string, &schema.to_string_lossy());
    }

    let conn = ConnSource::Pool(crate::db::create_pool(&connection_string));
    let state = S::new(conn, Templates::load(S::APP));
    state.before_serve(&connection_string);

    let listener = tokio::net::TcpListener::bind("0.0.0.0:3000")
        .await
        .expect("failed to bind to port 3000");
    tracing::info!("Serving {domain} on {}", listener.local_addr().unwrap());
    axum::serve(listener, state.router(domain))
        .await
        .expect("server exited with error");
}

fn _log_filter(default: &str) -> tracing_subscriber::EnvFilter {
    tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| default.into())
}
