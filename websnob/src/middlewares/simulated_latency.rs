//! Adds artificial delay to every request in development so the UI can be
//! tested under realistic network conditions. Gated via `option_layer` in the router.

use axum::middleware::Next;

pub async fn simulated_latency(
    req: axum::extract::Request,
    next: Next,
) -> axum::response::Response {
    use rand::Rng;
    let delay = rand::rng().random_range(200..400);
    tokio::time::sleep(std::time::Duration::from_millis(delay)).await;

    next.run(req).await
}
