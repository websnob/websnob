use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum_extra::extract::cookie::{Cookie, CookieJar};

use crate::flash::COOKIE_NAME;

pub async fn flash_messages(jar: CookieJar, req: axum::extract::Request, next: Next) -> Response {
    let flash_cookie = jar.get(COOKIE_NAME);
    let resp = next.run(req).await;

    // If there's no flash cookie, do nothing.
    if flash_cookie.is_none() {
        return resp;
    }

    // If the handler set a new flash cookie, keep it.
    for header in resp.headers().get_all("set-cookie") {
        if header
            .to_str()
            .unwrap_or_default()
            .starts_with(&COOKIE_NAME)
        {
            return resp;
        }
    }

    // If the handler does not set a new flash cookie, remove the old flash cookie.
    let jar = jar.remove(Cookie::build(COOKIE_NAME).path("/"));
    (jar, resp).into_response()
}
