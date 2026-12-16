use axum::extract::{FromRef, FromRequestParts, Request, State};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

use crate::auth::SessionAuthable;
use crate::db::{ConnSource, DbConn};
use crate::error::WebsnobError;
use crate::session::Session;

/// Like `authenticate_session`, but lets a request without a valid session through, unidentified.
pub async fn identify_session<T: SessionAuthable, S>(
    State(state): State<S>,
    session: Session,
    req: Request,
    next: Next,
) -> Response
where
    ConnSource: FromRef<S>,
    S: Send + Sync,
{
    // Without a live sign-in there is nobody to look up, so the request needs no connection.
    if !session
        .signed_in()
        .is_some_and(|sign_in| sign_in.is_live_for::<T>())
    {
        return next.run(req).await;
    }

    let (mut parts, body) = req.into_parts();
    let conn = match DbConn::from_request_parts(&mut parts, &state).await {
        Ok(conn) => conn,
        Err(e) => return e.into_response(),
    };
    let mut req = Request::from_parts(parts, body);

    // Diesel blocks, so the lookup runs on the blocking pool, in the request's trace and at its time.
    let (conn, authable) = crate::spawn_blocking::off_the_runtime(move || {
        let mut conn = conn;
        let authable = T::from_session(&session, &mut conn);
        (conn, authable)
    })
    .await;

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
