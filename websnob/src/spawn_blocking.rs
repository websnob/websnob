use std::future::Future;
use std::pin::Pin;

use axum::body::Body;
use axum::extract::{FromRequest, FromRequestParts};
use axum::handler::Handler;
use axum::http::Request;
use axum::response::{IntoResponse, Response};
use axum::routing::MethodRouter;
use tokio::task;

use crate::monitoring_backend;
use crate::permissions::{reset_checked, transfer_permissions_checked};

/// Re-raises a panic from the blocking thread in the request's task. The panic has already been
/// reported (see `Monitoring::tracing_layer`), and `resume_unwind` (unlike `panic!`) does not run
/// the panic hook again.
fn reraise(error: task::JoinError) -> Response {
    if error.is_panic() {
        std::panic::resume_unwind(error.into_panic())
    }
    panic!("blocking handler was cancelled: {error}")
}

/// Runs `f` on the blocking pool in the request's monitoring context and at its frozen `clock::NOW`, neither of which a blocking thread inherits.
pub(crate) async fn in_request_context<R: Send + 'static>(
    f: impl FnOnce() -> R + Send + 'static,
) -> Result<R, task::JoinError> {
    let context = monitoring_backend::current_context();
    let frozen_now = crate::clock::NOW.try_with(|now| *now).ok();
    task::spawn_blocking(move || {
        let run = || monitoring_backend::run_in_context(context, f);
        match frozen_now {
            Some(now) => crate::clock::NOW.sync_scope(now, run),
            None => run(),
        }
    })
    .await
}

/// Runs a middleware's Diesel work on the blocking pool, so it never stalls the async runtime; a panic in it is the request's panic.
pub(crate) async fn off_the_runtime<R: Send + 'static>(
    f: impl FnOnce() -> R + Send + 'static,
) -> R {
    match in_request_context(f).await {
        Ok(result) => result,
        Err(error) if error.is_panic() => std::panic::resume_unwind(error.into_panic()),
        Err(error) => panic!("blocking work was cancelled: {error}"),
    }
}

/// Runs a handler on the blocking pool, in the request's context (see `in_request_context`).
async fn run_blocking(handler: impl FnOnce() -> Response + Send + 'static) -> Response {
    in_request_context(move || {
        reset_checked();
        transfer_permissions_checked(handler())
    })
    .await
    .unwrap_or_else(reraise)
}

pub fn get<F, T, S>(f: F) -> MethodRouter<S>
where
    SpawnBlocking<F>: Handler<T, S>,
    T: 'static,
    S: Clone + Send + Sync + 'static,
{
    axum::routing::get(spawn_block(f))
}

pub fn post<F, T, S>(f: F) -> MethodRouter<S>
where
    SpawnBlocking<F>: Handler<T, S>,
    T: 'static,
    S: Clone + Send + Sync + 'static,
{
    axum::routing::post(spawn_block(f))
}

pub fn put<F, T, S>(f: F) -> MethodRouter<S>
where
    SpawnBlocking<F>: Handler<T, S>,
    T: 'static,
    S: Clone + Send + Sync + 'static,
{
    axum::routing::put(spawn_block(f))
}

pub fn patch<F, T, S>(f: F) -> MethodRouter<S>
where
    SpawnBlocking<F>: Handler<T, S>,
    T: 'static,
    S: Clone + Send + Sync + 'static,
{
    axum::routing::patch(spawn_block(f))
}

pub fn delete<F, T, S>(f: F) -> MethodRouter<S>
where
    SpawnBlocking<F>: Handler<T, S>,
    T: 'static,
    S: Clone + Send + Sync + 'static,
{
    axum::routing::delete(spawn_block(f))
}

pub fn spawn_block<F>(f: F) -> SpawnBlocking<F> {
    SpawnBlocking(f)
}

pub struct SpawnBlocking<F>(F);

impl<F: Clone> Clone for SpawnBlocking<F> {
    fn clone(&self) -> Self {
        SpawnBlocking(self.0.clone())
    }
}

// 0-arg: no extraction needed
impl<F, R, S> Handler<(), S> for SpawnBlocking<F>
where
    F: Fn() -> R + Clone + Send + Sync + 'static,
    R: IntoResponse + Send + 'static,
    S: Send + Sync + 'static,
{
    type Future = Pin<Box<dyn Future<Output = Response> + Send + 'static>>;

    fn call(self, _req: Request<Body>, _state: S) -> Self::Future {
        Box::pin(run_blocking(move || self.0().into_response()))
    }
}

// N-arg: first N-1 via FromRequestParts, last via FromRequest.
// The marker type M lets the last arg be either FromRequest<S, ViaRequest>
// or FromRequestParts<S> (which gets FromRequest<S, ViaParts> via blanket impl).
// Add more invocations below to support higher arities.
macro_rules! impl_spawn_blocking {
    ([$($ty:ident),*], $last:ident) => {
        #[allow(non_snake_case, unused_mut)]
        impl<F, $($ty,)* $last, R, S, M> Handler<(M, $($ty,)* $last,), S> for SpawnBlocking<F>
        where
            F: Fn($($ty,)* $last) -> R + Clone + Send + Sync + 'static,
            $( $ty: FromRequestParts<S> + Send + 'static, )*
            $last: FromRequest<S, M> + Send + 'static,
            R: IntoResponse + Send + 'static,
            S: Send + Sync + 'static,
            M: Send + 'static,
        {
            type Future = Pin<Box<dyn Future<Output = Response> + Send + 'static>>;

            fn call(self, req: Request<Body>, state: S) -> Self::Future {
                Box::pin(async move {
                    let (mut parts, body) = req.into_parts();
                    $(
                        let $ty = match $ty::from_request_parts(&mut parts, &state).await {
                            Ok(v) => v,
                            Err(r) => return r.into_response(),
                        };
                    )*
                    let $last = match $last::from_request(
                        Request::from_parts(parts, body), &state,
                    ).await {
                        Ok(v) => v,
                        Err(r) => return r.into_response(),
                    };
                    run_blocking(move || self.0($($ty,)* $last).into_response()).await
                })
            }
        }
    };
}

impl_spawn_blocking!([], T1);
impl_spawn_blocking!([T1], T2);
impl_spawn_blocking!([T1, T2], T3);
impl_spawn_blocking!([T1, T2, T3], T4);
impl_spawn_blocking!([T1, T2, T3, T4], T5);
impl_spawn_blocking!([T1, T2, T3, T4, T5], T6);

#[cfg(test)]
mod tests {
    use axum::Router;
    use axum::body::Body;
    use axum::http::Request;
    use chrono::{TimeZone, Utc};
    use tower::ServiceExt;

    fn now() -> String {
        crate::clock::now().to_rfc3339()
    }

    #[test]
    fn test_a_handler_sees_the_frozen_clock() {
        let frozen = Utc.with_ymd_and_hms(2020, 2, 29, 12, 0, 0).unwrap();
        let router = Router::new().route("/now", super::get(now));
        let request = Request::builder().uri("/now").body(Body::empty()).unwrap();

        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let body = runtime.block_on(crate::clock::NOW.scope(frozen, async {
            let response = router.oneshot(request).await.unwrap();
            axum::body::to_bytes(response.into_body(), usize::MAX)
                .await
                .unwrap()
        }));

        assert_eq!(body, frozen.to_rfc3339());
    }
}
