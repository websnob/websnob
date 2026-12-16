use std::sync::Arc;

use axum::Router;
use axum::extract::FromRef;
use websnob::AppInfo;
use websnob::WebsnobState;
use websnob::db::ConnSource;
use websnob::translations::Translations;

use crate::templates::Templates;

#[derive(Clone, FromRef)]
pub struct AppState {
    pub conn: ConnSource,
    pub templates: Templates,
}

// Not a field of its own, so the derive can't make it: lets a handler take `State<Arc<Translations>>`.
impl FromRef<AppState> for Arc<Translations> {
    fn from_ref(state: &AppState) -> Arc<Translations> {
        state.templates.translations.clone()
    }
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
