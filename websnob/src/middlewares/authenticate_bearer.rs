use axum::{extract::Request, middleware::Next, response::Response};

use crate::auth::Authable;
use crate::db::DbConn;
use crate::error::WebsnobError;

pub async fn authenticate_bearer<T: Authable>(
    mut conn: DbConn,
    mut req: Request,
    next: Next,
) -> Result<Response, WebsnobError> {
    let token = req
        .headers()
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .ok_or(WebsnobError::Unauthorized)?;

    let authable = T::authenticate(token, &mut conn)?;
    crate::auth::monitor_user(&authable, &mut req);
    req.extensions_mut().insert(authable);

    conn.hand_over(&mut req);

    Ok(next.run(req).await)
}
