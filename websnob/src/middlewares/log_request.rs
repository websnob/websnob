use axum::body::Body;
use axum::extract::Request;
use axum::middleware::Next;
use axum::response::Response;
use http_body_util::BodyExt;

pub async fn log_request(request: Request<Body>, next: Next) -> Response {
    let method = request.method().clone();
    let uri = request.uri().clone();
    let path = uri.path().to_owned();

    let params = uri
        .query()
        .map(_logged_params)
        .unwrap_or(serde_json::Value::Null);

    if params.is_null() {
        tracing::debug!(%method, path, "request");
    } else {
        tracing::debug!(%method, path, params = %params, "request");
    }

    let response = next.run(request).await;
    let status = response.status().as_u16();

    if status >= 400 {
        let (parts, body) = response.into_parts();
        let bytes = body.collect().await.unwrap().to_bytes();
        let response_body = String::from_utf8_lossy(&bytes);
        tracing::warn!(%method, path, status, body = %response_body, "request failed");
        Response::from_parts(parts, Body::from(bytes))
    } else {
        tracing::debug!(%method, path, status, "request completed");
        response
    }
}

/// The query's parameters for the log: decoded first, so an encoded name like `pass%77ord` is redacted too.
fn _logged_params(query: &str) -> serde_json::Value {
    let pairs: serde_json::Map<String, serde_json::Value> =
        form_urlencoded::parse(query.as_bytes())
            .into_owned()
            .map(|(k, v)| (k, serde_json::Value::String(v)))
            .collect();
    crate::json_or_form::redact(&serde_json::Value::Object(pairs))
}

#[cfg(test)]
mod tests {
    #[test]
    fn test_logged_params_redact_credentials_even_encoded() {
        let params = super::_logged_params("pass%77ord=hunter2&current_password=x&won=cowboy");
        assert_eq!(params["password"], "[REDACTED]");
        assert_eq!(params["current_password"], "[REDACTED]");
        assert_eq!(params["won"], "cowboy");
    }
}
