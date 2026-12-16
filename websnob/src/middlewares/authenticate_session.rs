use axum::http::{Method, StatusCode, header};
use axum::response::IntoResponse;
use axum::{middleware::Next, response::Response};

use crate::auth::SessionAuthable;
use crate::db::DbConn;
use crate::error::WebsnobError;
use crate::session::Session;

/// Lets only a signed-in `T` through. A signed-out page load is redirected to
/// `T::SIGN_IN_PATH` with `?return_to=` the page; anything else, like a form submission or a
/// request that asks for JSON, is answered with a 401.
pub async fn authenticate_session<T: SessionAuthable>(
    session: Session,
    conn: DbConn,
    mut req: axum::extract::Request,
    next: Next,
) -> Result<Response, WebsnobError> {
    // Diesel blocks, so the lookup runs on the blocking pool, in the request's trace and at its time.
    let (conn, authable) = crate::spawn_blocking::off_the_runtime(move || {
        let mut conn = conn;
        let authable = T::from_session(&session, &mut conn);
        (conn, authable)
    })
    .await;
    let authable = match authable {
        Ok(authable) => authable,
        Err(WebsnobError::Unauthorized) if _is_page_load(&req) => {
            return Ok(_redirect_to_sign_in(&req, T::SIGN_IN_PATH));
        }
        Err(e) => return Err(e),
    };
    crate::auth::monitor_user(&authable, &mut req);
    req.extensions_mut().insert(authable);

    conn.hand_over(&mut req);

    Ok(next.run(req).await)
}

// A GET a browser makes to show a page, rather than an API client asking for JSON.
fn _is_page_load(req: &axum::extract::Request) -> bool {
    let wants_json = req
        .headers()
        .get(header::ACCEPT)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|accept| accept.contains("application/json"));
    (req.method() == Method::GET || req.method() == Method::HEAD) && !wants_json
}

fn _redirect_to_sign_in(req: &axum::extract::Request, sign_in_path: &str) -> Response {
    let page = req.uri().path_and_query().map_or("/", |pq| pq.as_str());
    let return_to: String = form_urlencoded::byte_serialize(page.as_bytes()).collect();
    let location = format!("{sign_in_path}?return_to={return_to}");
    (StatusCode::SEE_OTHER, [(header::LOCATION, location)]).into_response()
}

/// `return_to` if it is a path on this site, so a sign-in link can't send the user elsewhere.
pub fn safe_return_to(return_to: Option<&str>) -> Option<&str> {
    return_to
        .filter(|path| path.starts_with('/') && !path.starts_with("//") && !path.contains('\\'))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use axum::Router;
    use axum::body::Body;
    use axum::http::Request;
    use axum::middleware;
    use diesel::PgConnection;
    use diesel::prelude::*;
    use tower::ServiceExt;

    use crate::auth::{Authable, SessionAuthable};
    use crate::db::{ConnSource, DbConn, build_pool};
    use crate::error::WebsnobError;
    use crate::session::{SignIn, cookie_value};

    // An account type whose lookup answers `found`, without a table.
    macro_rules! account {
        ($name:ident, $found:expr $(, $sign_in_path:literal)?) => {
            #[derive(Clone, diesel::QueryableByName)]
            struct $name {
                #[diesel(sql_type = diesel::sql_types::BigInt)]
                id: i64,
            }

            impl Authable for $name {
                const AUTHABLE_TYPE: &'static str = stringify!($name);
                fn authable_id(&self) -> i64 {
                    self.id
                }
            }

            impl SessionAuthable for $name {
                const TABLE: &'static str = "unused";
                $(const SIGN_IN_PATH: &'static str = $sign_in_path;)?
                fn session_epoch(&self) -> i64 {
                    0
                }
                fn find_signed_in(_sign_in: &SignIn, conn: &mut PgConnection) -> Result<Self, WebsnobError> {
                    let found: fn(&mut PgConnection) -> Result<(), WebsnobError> = $found;
                    found(conn).map(|()| $name { id: 1 })
                }
            }
        };
    }

    account!(Anyone, |conn| diesel::sql_query("SELECT 1")
        .execute(conn)
        .map(|_| ())
        .map_err(|e| WebsnobError::one(e.to_string())));
    account!(Nobody, |_| Err(WebsnobError::Unauthorized));
    // `Handle::block_on` panics on the async runtime's own threads, so this lookup passes only on the blocking pool.
    account!(OffTheRuntime, |_| {
        tokio::runtime::Handle::current().block_on(async {});
        Ok(())
    });
    account!(
        NobodyAdmin,
        |_| Err(WebsnobError::Unauthorized),
        "/admin-session/new"
    );

    // The cookie of a session signed in as a `T`.
    fn signed_in_as<T: SessionAuthable>(account: T) -> String {
        crate::secrets::set_env(crate::secrets::Env::Test);
        format!("session={}", cookie_value(SignIn::of(&account)))
    }

    // How many times the pool handed this connection out again after creating it.
    fn recycle_count(conn: DbConn) -> String {
        match &conn {
            DbConn::Prod(object) => deadpool::managed::Object::metrics(object)
                .recycle_count
                .to_string(),
            DbConn::Test { .. } => unreachable!("the test uses a pool"),
        }
    }

    #[test]
    fn test_the_handler_gets_the_connection_the_session_was_looked_up_on() {
        crate::secrets::set_env(crate::secrets::Env::Test);
        let database = crate::db::database();
        crate::db::find_or_create_database(&database);
        let url = database.connection_string();
        let source = ConnSource::Pool(build_pool(&url, 1, Duration::from_secs(1)));
        let router = Router::new()
            .route("/", crate::spawn_blocking::get(recycle_count))
            .layer(middleware::from_fn_with_state(
                source.clone(),
                super::authenticate_session::<Anyone>,
            ))
            .layer(middleware::from_fn(crate::session::session))
            .with_state(source);
        let request = Request::get("/")
            .header("cookie", signed_in_as(Anyone { id: 1 }))
            .body(Body::empty())
            .unwrap();

        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        let body = runtime.block_on(async {
            let response = router.oneshot(request).await.unwrap();
            axum::body::to_bytes(response.into_body(), usize::MAX)
                .await
                .unwrap()
        });

        assert_eq!(
            body, "0",
            "the handler checked the connection out a second time"
        );
    }

    #[test]
    fn test_safe_return_to() {
        assert_eq!(
            super::safe_return_to(Some("/items?page=2")),
            Some("/items?page=2")
        );
        assert_eq!(super::safe_return_to(Some("//evil.example")), None);
        assert_eq!(super::safe_return_to(Some("/\\evil.example")), None);
        assert_eq!(super::safe_return_to(Some("https://evil.example")), None);
        assert_eq!(super::safe_return_to(Some("")), None);
        assert_eq!(super::safe_return_to(None), None);
    }

    fn _response_for<T: SessionAuthable>(request: Request<Body>) -> axum::response::Response {
        crate::secrets::set_env(crate::secrets::Env::Test);
        let database = crate::db::database();
        crate::db::find_or_create_database(&database);
        let url = database.connection_string();
        let source = ConnSource::Pool(build_pool(&url, 1, Duration::from_secs(1)));
        let router = Router::new()
            .route("/", crate::spawn_blocking::get(|| "secret"))
            .route("/write", crate::spawn_blocking::post(|| "secret"))
            .layer(middleware::from_fn_with_state(
                source.clone(),
                super::authenticate_session::<T>,
            ))
            .layer(middleware::from_fn(crate::session::session))
            .with_state(source);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        runtime.block_on(router.oneshot(request)).unwrap()
    }

    #[test]
    fn test_a_signed_out_page_load_is_sent_to_sign_in() {
        let response =
            _response_for::<Nobody>(Request::get("/?page=2").body(Body::empty()).unwrap());
        assert_eq!(response.status(), 303);
        assert_eq!(
            response.headers()["location"],
            "/session/new?return_to=%2F%3Fpage%3D2"
        );

        let response = _response_for::<Nobody>(
            Request::get("/")
                .header("cookie", signed_in_as(Nobody { id: 1 }))
                .body(Body::empty())
                .unwrap(),
        );
        assert_eq!(response.status(), 303);
    }

    #[test]
    fn test_the_lookup_runs_off_the_async_runtime() {
        let response = _response_for::<OffTheRuntime>(
            Request::get("/")
                .header("cookie", signed_in_as(OffTheRuntime { id: 1 }))
                .body(Body::empty())
                .unwrap(),
        );
        assert_eq!(response.status(), 200);
    }

    #[test]
    fn test_each_account_type_signs_in_on_its_own_page() {
        let response = _response_for::<NobodyAdmin>(Request::get("/").body(Body::empty()).unwrap());
        assert_eq!(response.status(), 303);
        assert_eq!(
            response.headers()["location"],
            "/admin-session/new?return_to=%2F"
        );
    }

    #[test]
    fn test_signed_out_json_and_writes_get_a_401() {
        let response = _response_for::<Nobody>(
            Request::get("/")
                .header("accept", "application/json")
                .body(Body::empty())
                .unwrap(),
        );
        assert_eq!(response.status(), 401);

        let response =
            _response_for::<Nobody>(Request::post("/write").body(Body::empty()).unwrap());
        assert_eq!(response.status(), 401);
    }
}
