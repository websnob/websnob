use axum::Router;
use axum::middleware;
use axum::routing::get as async_get;
use websnob::middlewares::{authenticate_session, default_middleware, ensure_permissions_checked, identify_session};
use websnob::resources::ResourceExt;

use crate::APP;
use crate::app_state::AppState;
use crate::handlers::*;
use crate::models::User;

pub fn router(state: AppState, domain: &'static str) -> Router {
    let guest = Router::new()
        .route("/", async_get(root::index))
        .resource("/session", |r| r.new(session::new).create(session::create).destroy(session::destroy))
        .layer(middleware::from_fn_with_state(state.clone(), identify_session::<User, AppState>));

    let authenticated = Router::new()
        .resources("/items", |r| {
            r.index(items::index)
                .create(items::create)
                .new(items::new)
                .show(items::show)
                .edit(items::edit)
                .update(items::update)
                .destroy(items::destroy)
        })
        .layer(middleware::from_fn(ensure_permissions_checked))
        .layer(middleware::from_fn_with_state(state.clone(), authenticate_session::<User>));

    let router = Router::new()
        .route("/health", async_get(health::health_check))
        .route("/version", async_get(version::version))
        .merge(guest)
        .merge(authenticated)
        .nest_service("/static", websnob::static_files::serve(&APP))
        .nest_service(&APP.immutable_static_path(), websnob::static_files::serve_immutable(&APP))
        .fallback(not_found::not_found)
        .with_state(state);

    default_middleware(router, domain, APP.error_page)
}
