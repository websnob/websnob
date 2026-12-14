use axum::extract::{FromRef, FromRequestParts, Request, State};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum_extra::extract::cookie::CookieJar;

use crate::auth::Authable;
use crate::db::{ConnSource, DbConn};
use crate::error::WebsnobError;

/// Like `authenticate_session`, but lets a request without a valid session through, unidentified.
pub async fn identify_session<T: Authable, S>(
    State(state): State<S>,
    jar: CookieJar,
    req: Request,
    next: Next,
) -> Response
where
    ConnSource: FromRef<S>,
    S: Send + Sync,
{
    // Without a cookie there is nobody to look up, so the request needs no connection.
    let Some(token) = jar.get("session").map(|c| c.value().to_owned()) else {
        return next.run(req).await;
    };

    let (mut parts, body) = req.into_parts();
    let conn = match DbConn::from_request_parts(&mut parts, &state).await {
        Ok(conn) => conn,
        Err(e) => return e.into_response(),
    };
    let mut req = Request::from_parts(parts, body);

    // Diesel blocks, so the lookup runs on the blocking pool, in the request's trace and at its time.
    let (conn, authable) = crate::spawn_blocking::in_request_context(move || {
        let mut conn = conn;
        let authable = T::authenticate(&token, &mut conn);
        (conn, authable)
    })
    .await
    // A panic in the lookup is the request's panic, for the panic middleware to report, not a signed-out visitor.
    .unwrap_or_else(|error| std::panic::resume_unwind(error.into_panic()));

    // Only a missing or expired session makes an anonymous visitor; a failing database is the request's error.
    match authable {
        Ok(authable) => {
            crate::auth::monitor_user(&authable, &mut req);
            req.extensions_mut().insert(authable);
        }
        Err(WebsnobError::Unauthorized) => {}
        Err(error) => return error.into_response(),
    }
    conn.hand_over(&mut req);
    next.run(req).await
}
