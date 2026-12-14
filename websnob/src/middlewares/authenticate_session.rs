use axum::{middleware::Next, response::Response};
use axum_extra::extract::cookie::CookieJar;

use crate::auth::Authable;
use crate::db::DbConn;
use crate::error::WebsnobError;

pub async fn authenticate_session<T: Authable>(
    jar: CookieJar,
    mut conn: DbConn,
    mut req: axum::extract::Request,
    next: Next,
) -> Result<Response, WebsnobError> {
    let token = jar
        .get("session")
        .map(|c| c.value().to_owned())
        .ok_or(WebsnobError::Unauthorized)?;

    let authable = T::authenticate(&token, &mut conn)?;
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
    use diesel::prelude::*;
    use tower::ServiceExt;

    use crate::auth::Authable;
    use crate::db::{ConnSource, DbConn, build_pool};
    use crate::error::WebsnobError;

    #[derive(Clone)]
    struct Anyone;

    impl Authable for Anyone {
        const AUTHABLE_TYPE: &'static str = "Anyone";

        fn authenticate(_token: &str, conn: &mut PgConnection) -> Result<Self, WebsnobError> {
            diesel::sql_query("SELECT 1")
                .execute(conn)
                .map_err(|e| WebsnobError::one(e.to_string()))?;
            Ok(Anyone)
        }

        fn authable_id(&self) -> i64 {
            1
        }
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
        let url = crate::secrets::get("DATABASE_URL");
        crate::db::find_or_create_database(&url);
        let source = ConnSource::Pool(build_pool(&url, 1, Duration::from_secs(1)));
        let router = Router::new()
            .route("/", crate::spawn_blocking::get(recycle_count))
            .layer(middleware::from_fn_with_state(
                source.clone(),
                super::authenticate_session::<Anyone>,
            ))
            .with_state(source);
        let request = Request::get("/")
            .header("cookie", "session=token")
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
}
