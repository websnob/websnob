use axum::{extract::Request, middleware::Next, response::Response};

use crate::auth::BearerAuthable;
use crate::db::DbConn;
use crate::error::WebsnobError;

pub async fn authenticate_bearer<T: BearerAuthable>(
    conn: DbConn,
    mut req: Request,
    next: Next,
) -> Result<Response, WebsnobError> {
    let token = req
        .headers()
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .ok_or(WebsnobError::Unauthorized)?
        .to_owned();

    // Diesel blocks, so the lookup runs on the blocking pool, in the request's trace and at its time.
    let (conn, authable) = crate::spawn_blocking::off_the_runtime(move || {
        let mut conn = conn;
        let authable = T::authenticate(&token, &mut conn);
        (conn, authable)
    })
    .await;
    let authable = authable?;
    crate::auth::monitor_user(&authable, &mut req);
    req.extensions_mut().insert(authable);

    conn.hand_over(&mut req);

    Ok(next.run(req).await)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use axum::Router;
    use axum::body::Body;
    use axum::http::Request;
    use axum::middleware;
    use diesel::PgConnection;
    use tower::ServiceExt;

    use crate::auth::{Authable, BearerAuthable};
    use crate::db::{ConnSource, build_pool};
    use crate::error::WebsnobError;

    #[derive(Clone)]
    struct Client;

    impl Authable for Client {
        const AUTHABLE_TYPE: &'static str = "Client";
        fn authable_id(&self) -> i64 {
            1
        }
    }

    // `Handle::block_on` panics on the async runtime's own threads, so this lookup passes only on the blocking pool.
    impl BearerAuthable for Client {
        fn authenticate(token: &str, _conn: &mut PgConnection) -> Result<Self, WebsnobError> {
            tokio::runtime::Handle::current().block_on(async {});
            if token == "valid" {
                Ok(Client)
            } else {
                Err(WebsnobError::Unauthorized)
            }
        }
    }

    fn status(authorization: Option<&str>) -> u16 {
        crate::secrets::set_env(crate::secrets::Env::Test);
        let database = crate::db::database();
        crate::db::find_or_create_database(&database);
        let source = ConnSource::Pool(build_pool(
            &database.connection_string(),
            1,
            Duration::from_secs(1),
        ));
        let router = Router::new()
            .route("/", crate::spawn_blocking::get(|| "secret"))
            .layer(middleware::from_fn_with_state(
                source.clone(),
                super::authenticate_bearer::<Client>,
            ))
            .with_state(source);
        let mut request = Request::get("/");
        if let Some(authorization) = authorization {
            request = request.header("authorization", authorization);
        }
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        runtime
            .block_on(router.oneshot(request.body(Body::empty()).unwrap()))
            .unwrap()
            .status()
            .as_u16()
    }

    #[test]
    fn test_a_valid_token_is_looked_up_off_the_async_runtime() {
        assert_eq!(status(Some("Bearer valid")), 200);
    }

    #[test]
    fn test_a_missing_or_unknown_token_is_a_401() {
        assert_eq!(status(None), 401);
        assert_eq!(status(Some("Bearer nope")), 401);
    }
}
