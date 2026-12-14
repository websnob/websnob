use axum::Router;
use axum::extract::FromRef;
use websnob::AppInfo;
use websnob::WebsnobState;
use websnob::db::ConnSource;

use crate::templates::Templates;

#[derive(Clone, FromRef)]
pub struct AppState {
    pub conn: ConnSource,
    pub templates: Templates,
}

impl WebsnobState for AppState {
    const APP: &'static AppInfo = &crate::APP;

    fn new(conn: ConnSource, templates: Templates) -> Self {
        AppState {
            conn,
            templates,
        }
    }

    fn router(self, domain: &'static str) -> Router {
        crate::router::router(self, domain)
    }
}
