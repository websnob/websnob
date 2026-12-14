use std::collections::HashMap;

use axum::http::request::Parts;
use websnob::templates::TemplateContext;
use websnob::tera::{self, Value};

pub use websnob::templates::Templates;

use crate::app_state::AppState;
use crate::models::User;

impl TemplateContext for AppState {
    // Variables set here are worked out again for every request, next to websnob's `base_path`, `flash`, ...
    fn template_context(&self, parts: &Parts, context: &mut HashMap<String, Value>) {
        let current_user = parts.extensions.get::<User>();
        context.insert("current_user".into(), tera::to_value(current_user).unwrap());
    }
}
