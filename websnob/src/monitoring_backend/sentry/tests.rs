//! What websnob reports to Sentry: everything here reads back what was sent, through
//! [`capturing_hub`].

use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::middleware::from_fn_with_state;
use diesel::pg::PgConnection;
use diesel::prelude::*;
use diesel::sql_types::Text;
use sentry::SentryFutureExt;
use sentry::protocol::{
    Context, MonitorCheckInStatus, MonitorIntervalUnit, MonitorSchedule, SpanStatus,
};
use tower::ServiceExt;

use super::testing::capturing_hub;
use super::{Sentry, monitor_slug};
use crate::auth::{Authable, BearerAuthable, SessionAuthable};
use crate::db::{ConnSource, DbConn, build_pool, create_pool};
use crate::error::WebsnobError;
use crate::middlewares::{authenticate_bearer, authenticate_session};
use crate::monitoring_backend::{IntervalUnit, JobSchedule, Monitoring, QuerySpans};
use crate::session::{SignIn, cookie_value};

const HOURLY: JobSchedule = JobSchedule {
    every: 1,
    unit: IntervalUnit::Hour,
};

fn test_url() -> String {
    crate::secrets::set_env(crate::secrets::Env::Test);
    let database = crate::db::database();
    crate::db::find_or_create_database(&database);
    database.connection_string()
}

fn run_query() -> &'static str {
    let mut conn = PgConnection::establish(&test_url()).unwrap();
    conn.set_instrumentation(QuerySpans::default());

    diesel::sql_query("SELECT $1::text AS secret")
        .bind::<Text, _>("hunter2")
        .execute(&mut conn)
        .unwrap();
    "ok"
}

// ── Requests ──────────────────────────────────────────────────────────────────

// Covers both halves: `spawn_blocking` must run the handler in the request's context, and
// the query must land on that request's transaction as a `db.sql.query` span. Sentry's slow
// DB query detection sees nothing if either is missing.
#[test]
fn queries_in_a_blocking_handler_become_spans_on_the_request_transaction() {
    let router = Sentry::instrument_router(
        Router::new().route("/query", crate::spawn_blocking::get(run_query)),
    );
    let request = Request::builder()
        .uri("/query")
        .body(Body::empty())
        .unwrap();

    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let transactions =
        runtime.block_on(super::testing::sentry_transactions(router.oneshot(request)));

    assert_eq!(
        transactions.len(),
        1,
        "expected one transaction for the request"
    );
    let query_spans: Vec<_> = transactions[0]
        .spans
        .iter()
        .filter(|s| s.op.as_deref() == Some("db.sql.query"))
        .collect();
    assert_eq!(
        query_spans.len(),
        1,
        "expected the handler's query as a span"
    );
    assert_eq!(
        query_spans[0].description.as_deref(),
        Some("SELECT $1::text AS secret")
    );
    assert_eq!(
        query_spans[0].data.get("db.system"),
        Some(&"postgresql".into())
    );
}

fn boom() -> &'static str {
    panic!("boom")
}

#[test]
fn a_panicking_handler_fails_the_request_transaction() {
    let router = crate::middlewares::default_middleware(
        Router::new().route("/boom", crate::spawn_blocking::get(boom)),
        "localhost",
        "<h1>{{ status_code }} {{ message }}</h1>",
    );
    let request = Request::builder().uri("/boom").body(Body::empty()).unwrap();

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    let transactions =
        runtime.block_on(super::testing::sentry_transactions(router.oneshot(request)));

    let Some(Context::Trace(trace)) = transactions[0].contexts.get("trace") else {
        panic!("the request's transaction has no trace context");
    };
    assert_eq!(trace.status, Some(SpanStatus::InternalError));
}

// ── Users ─────────────────────────────────────────────────────────────────────

/// Accepts the token "good", and any session signed in as a Tester, as authable 7, without touching the database.
#[derive(Clone, diesel::QueryableByName)]
struct Tester {
    #[diesel(sql_type = diesel::sql_types::BigInt)]
    id: i64,
}

impl Authable for Tester {
    const AUTHABLE_TYPE: &'static str = "Tester";

    fn authable_id(&self) -> i64 {
        self.id
    }
}

impl BearerAuthable for Tester {
    fn authenticate(token: &str, _conn: &mut PgConnection) -> Result<Self, WebsnobError> {
        if token == "good" {
            Ok(Tester { id: 7 })
        } else {
            Err(WebsnobError::Unauthorized)
        }
    }
}

impl SessionAuthable for Tester {
    const TABLE: &'static str = "unused";

    fn session_epoch(&self) -> i64 {
        0
    }

    fn find_signed_in(_sign_in: &SignIn, _conn: &mut PgConnection) -> Result<Self, WebsnobError> {
        Ok(Tester { id: 7 })
    }
}

/// Sends `request` through the middleware `authenticate` adds and the monitoring layers
/// `default_middleware` uses, returning the status and the user on the request's transaction.
fn send(
    authenticate: impl FnOnce(Router, ConnSource) -> Router,
    request: Request<Body>,
) -> (StatusCode, Option<sentry::User>) {
    let source = ConnSource::Pool(create_pool(&test_url()));
    let router = Sentry::instrument_router(authenticate(
        Router::new().route("/", axum::routing::get(|| async { "ok" })),
        source,
    ));

    let (hub, transport) = capturing_hub();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    let status = runtime
        .block_on(router.oneshot(request).bind_hub(hub))
        .unwrap()
        .status();
    let user = transport
        .transactions()
        .first()
        .and_then(|t| t.user.clone());
    (status, user)
}

#[test]
fn a_bearer_request_reports_its_authable() {
    let request = Request::builder()
        .uri("/")
        .header("authorization", "Bearer good")
        .body(Body::empty())
        .unwrap();

    let (status, user) = send(
        |router, source| router.layer(from_fn_with_state(source, authenticate_bearer::<Tester>)),
        request,
    );

    assert_eq!(status, StatusCode::OK);
    assert_eq!(user.and_then(|u| u.id).as_deref(), Some("Tester:7"));
}

#[test]
fn a_session_request_reports_its_authable() {
    crate::secrets::set_env(crate::secrets::Env::Test);
    let request = Request::builder()
        .uri("/")
        .header(
            "cookie",
            format!("session={}", cookie_value(SignIn::of(&Tester { id: 7 }))),
        )
        .body(Body::empty())
        .unwrap();

    let (status, user) = send(
        |router, source| {
            router
                .layer(from_fn_with_state(source, authenticate_session::<Tester>))
                .layer(axum::middleware::from_fn(crate::session::session))
        },
        request,
    );

    assert_eq!(status, StatusCode::OK);
    let user = user.expect("the transaction should carry the user");
    assert_eq!(user.id.as_deref(), Some("Tester:7"));
    assert_eq!(user.email, None, "only the type and id are sent");
}

// ── Connection pool ───────────────────────────────────────────────────────────

/// Runs `request` as a request would: inside a transaction on a capturing hub. Returns what
/// `request` returned, and the transaction's last `pool.acquire` span.
fn in_request<T>(request: impl Future<Output = T>) -> (T, sentry::protocol::Span) {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    let (hub, transport) = capturing_hub();
    let result = runtime.block_on(
        async {
            let transaction =
                sentry::start_transaction(sentry::TransactionContext::new("GET /", "http.server"));
            sentry::configure_scope(|scope| scope.set_span(Some(transaction.clone().into())));
            let result = request.await;
            transaction.finish();
            result
        }
        .bind_hub(hub),
    );
    let transactions = transport.transactions();
    let span = transactions[0]
        .spans
        .iter()
        .rfind(|s| s.op.as_deref() == Some("pool.acquire"))
        .expect("expected a pool.acquire span")
        .clone();
    (result, span)
}

#[test]
fn waiting_for_a_connection_is_a_span_on_the_request() {
    let source = ConnSource::Pool(build_pool(&test_url(), 1, Duration::from_secs(5)));

    let (_, span) = in_request(async {
        let held = DbConn::acquire(&source).await.unwrap();
        // The pool's only connection comes back after 200ms, so the next checkout waits.
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(200)).await;
            drop(held);
        });
        DbConn::acquire(&source).await.map(|_| ()).unwrap();
    });

    // The first checkout found a free connection; the one that waited is the last span.
    assert_eq!(
        span.data.get("pool.available"),
        Some(&0.into()),
        "it started with none free"
    );
    let waited = span
        .timestamp
        .unwrap()
        .duration_since(span.start_timestamp)
        .unwrap();
    assert!(
        waited >= Duration::from_millis(150),
        "span should cover the wait, was {waited:?}"
    );
    assert_eq!(span.status, Some(SpanStatus::Ok));
    assert_eq!(span.data.get("pool.max_size"), Some(&1.into()));
}

#[test]
fn running_out_of_connections_is_a_timed_out_span() {
    let source = ConnSource::Pool(build_pool(&test_url(), 1, Duration::from_millis(100)));

    let (_, span) = in_request(async {
        let _held = DbConn::acquire(&source).await.unwrap();
        DbConn::acquire(&source)
            .await
            .err()
            .expect("the checkout should time out")
    });

    assert_eq!(span.status, Some(SpanStatus::DeadlineExceeded));
}

// ── Jobs ──────────────────────────────────────────────────────────────────────

#[test]
fn a_job_runs_as_a_transaction_and_checks_in() {
    let (hub, transport) = capturing_hub();

    let result = sentry::Hub::run(hub, || {
        Sentry::run_job("app::jobs::nightly_cleanup", Some(HOURLY), run_query)
    });

    assert_eq!(result.unwrap(), "ok");
    let check_ins = transport.check_ins();
    let statuses: Vec<_> = check_ins.iter().map(|c| c.status).collect();
    assert_eq!(
        statuses,
        [MonitorCheckInStatus::InProgress, MonitorCheckInStatus::Ok]
    );
    assert_eq!(
        check_ins[0].check_in_id, check_ins[1].check_in_id,
        "both must update the same run"
    );
    assert!(
        check_ins
            .iter()
            .all(|c| c.monitor_slug == "nightly-cleanup")
    );
    assert_eq!(
        check_ins[0].monitor_config.as_ref().unwrap().schedule,
        MonitorSchedule::Interval {
            value: 1,
            unit: MonitorIntervalUnit::Hour
        }
    );
    assert!(check_ins[1].duration.is_some());

    let transactions = transport.transactions();
    assert_eq!(transactions.len(), 1);
    assert_eq!(transactions[0].name.as_deref(), Some("nightly-cleanup"));
    assert!(
        transactions[0]
            .spans
            .iter()
            .any(|s| s.op.as_deref() == Some("db.sql.query")),
        "the job's queries must be spans on its transaction"
    );
}

#[test]
fn a_panicking_job_checks_in_as_an_error_and_returns_the_panic() {
    let (hub, transport) = capturing_hub();

    let result = sentry::Hub::run(hub, || {
        Sentry::run_job("app::jobs::broken", Some(HOURLY), || panic!("boom"))
    });

    assert!(result.is_err(), "the panic must reach the caller");
    let statuses: Vec<_> = transport.check_ins().iter().map(|c| c.status).collect();
    assert_eq!(
        statuses,
        [
            MonitorCheckInStatus::InProgress,
            MonitorCheckInStatus::Error
        ]
    );
}

#[test]
fn a_job_without_a_schedule_runs_as_a_transaction_without_check_ins() {
    let (hub, transport) = capturing_hub();

    sentry::Hub::run(hub, || {
        Sentry::run_job("app::jobs::every_ten_seconds", None, || ())
    })
    .unwrap();

    assert!(transport.check_ins().is_empty());
    assert_eq!(transport.transactions().len(), 1);
}

#[test]
fn run_once_reports_as_a_task_in_the_request_trace() {
    let url = test_url();
    let (hub, transport) = capturing_hub();

    let request_trace = sentry::Hub::run(hub, || {
        let request = sentry::start_transaction(sentry::TransactionContext::new(
            "GET /exports",
            "http.server",
        ));
        sentry::configure_scope(|scope| scope.set_span(Some(request.clone().into())));
        crate::schedule::run_once("app::exports::item_export", &url, |conn| {
            conn.set_instrumentation(QuerySpans::default());
            diesel::sql_query("SELECT 1").execute(conn).unwrap();
        });
        let trace = request.get_trace_context();
        request.finish();
        trace
    });

    // `run_once` returns before its thread has run, so wait for the task's transaction.
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    let task = loop {
        let task = transport
            .transactions()
            .into_iter()
            .find(|t| t.name.as_deref() == Some("item-export"));
        if let Some(task) = task {
            break task;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the one-off job never reported a transaction"
        );
        std::thread::sleep(Duration::from_millis(10));
    };

    let Some(Context::Trace(trace)) = task.contexts.get("trace") else {
        panic!("the task transaction has no trace context");
    };
    assert_eq!(trace.op.as_deref(), Some("task"));
    assert_eq!(
        trace.trace_id, request_trace.trace_id,
        "must continue the request's trace"
    );
    assert_eq!(trace.parent_span_id, Some(request_trace.span_id));
    assert!(
        task.spans
            .iter()
            .any(|s| s.op.as_deref() == Some("db.sql.query"))
    );
    assert!(
        transport.check_ins().is_empty(),
        "one-off jobs have no Crons monitor"
    );
}

#[test]
fn monitor_slugs_are_the_function_name_in_sentrys_format() {
    assert_eq!(
        monitor_slug("app::services::reports::send_all_overdue_reminder_emails_every_hour"),
        "send-all-overdue-reminder-emails-every-hour"
    );
    assert_eq!(monitor_slug("app::Jobs::{{closure}}"), "closure");
    assert_eq!(monitor_slug(&format!("app::{}", "a".repeat(60))).len(), 50);
}

// ── Logs ──────────────────────────────────────────────────────────────────────

/// The Sentry events produced by the logs `f` writes, through the app's tracing layer.
fn sentry_events_from_logs(f: impl FnOnce()) -> Vec<sentry::protocol::Event<'static>> {
    use tracing_subscriber::layer::SubscriberExt;

    let (hub, transport) = capturing_hub();
    let subscriber = tracing_subscriber::registry().with(Sentry::tracing_layer());
    tracing::subscriber::with_default(subscriber, || sentry::Hub::run(hub, f));
    transport.events()
}

#[test]
fn an_internal_error_is_reported_once_grouped_by_its_message() {
    use axum::response::IntoResponse;

    let events = sentry_events_from_logs(|| {
        let error = WebsnobError::Internal {
            msg: "boom".into(),
            hint: None,
            backtrace: std::backtrace::Backtrace::force_capture(),
        };
        let _ = error.into_response();
    });

    assert_eq!(events.len(), 1, "expected exactly one event: {events:?}");
    assert_eq!(events[0].message.as_deref(), Some("Internal error: boom"));
}

#[test]
fn an_error_about_a_panic_is_a_breadcrumb_not_a_second_event() {
    let events = sentry_events_from_logs(|| {
        tracing::error!(job = "nightly", panic = "boom", "panicked");
        tracing::error!("something else broke");
    });

    assert_eq!(
        events.len(),
        1,
        "only the unrelated error should be an event: {events:?}"
    );
    assert_eq!(events[0].message.as_deref(), Some("something else broke"));
    assert!(
        events[0]
            .breadcrumbs
            .values
            .iter()
            .any(|b| b.message.as_deref() == Some("panicked")),
        "the panic log should still be context on later events"
    );
}

fn slow() -> &'static str {
    std::thread::sleep(Duration::from_millis(500));
    "too late"
}

#[test]
fn a_timed_out_request_is_an_error_grouped_by_its_route() {
    let router = Router::new()
        .route("/slow/{id}", crate::spawn_blocking::get(slow))
        .layer(axum::middleware::from_fn_with_state(
            Duration::from_millis(50),
            crate::middlewares::request_timeout,
        ));
    let request = Request::builder()
        .uri("/slow/7")
        .body(Body::empty())
        .unwrap();

    let mut status = None;
    let events = sentry_events_from_logs(|| {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        status = Some(runtime.block_on(router.oneshot(request)).unwrap().status());
    });

    assert_eq!(status, Some(StatusCode::SERVICE_UNAVAILABLE));
    assert_eq!(events.len(), 1, "expected exactly one event: {events:?}");
    assert_eq!(
        events[0].message.as_deref(),
        Some("Request timed out: GET /slow/{id}")
    );
}
