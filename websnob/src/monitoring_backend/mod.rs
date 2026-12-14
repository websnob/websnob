//! The service websnob reports errors and performance to.
//!
//! Everything websnob reports goes through [`Monitoring`], implemented once per service, and
//! called through this module's functions, which use the service in use. Unlike storage, the
//! backend is fixed at compile time rather than chosen at runtime: it hooks into process-wide
//! machinery (the tracing subscriber, the router's layers, thread-local context) that is set up
//! once, before any request is served. The app picks it with the websnob Cargo feature of the
//! same name (`sentry`, the default); exactly one must be enabled.
//!
//! What is the same for every service lives here: Diesel queries become spans through
//! [`Monitoring::start_span`], and the app starts monitoring with [`init`] and [`tracing_layer`].

#[cfg(feature = "sentry")]
pub mod sentry;

#[cfg(not(feature = "sentry"))]
compile_error!("websnob needs a monitoring backend: enable its `sentry` feature");

use axum::Router;
use diesel::connection::{Instrumentation, InstrumentationEvent};

/// The monitoring service in use.
#[cfg(feature = "sentry")]
type Active = self::sentry::Sentry;

/// See [`Monitoring::Context`].
pub type Context = <Active as Monitoring>::Context;
/// See [`Monitoring::Span`].
pub type Span = <Active as Monitoring>::Span;

/// How a span ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpanStatus {
    Ok,
    Error,
    TimedOut,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IntervalUnit {
    Minute,
    Hour,
    Day,
    Week,
    Month,
    Year,
}

/// How often a scheduled job runs, so the service can tell when a run is missing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JobSchedule {
    pub every: u64,
    pub unit: IntervalUnit,
}

/// What websnob reports, and how a monitoring service receives it.
///
/// Reports belong to a *context*: one per request, and one per job run. A context is current on
/// the thread it was made on; work handed to another thread must take it along
/// ([`current_context`](Self::current_context), [`run_in_context`](Self::run_in_context)) or what
/// it reports loses its request.
pub trait Monitoring {
    /// Keeps the service running (and flushes it on drop); held for the life of the app.
    type Guard;
    /// The current request's or job's context, carried across threads.
    type Context: Send + 'static;
    type Span: Send + 'static;

    /// Starts reporting, or returns `None` when the service is not configured for this
    /// environment. `release` identifies the build, so an issue can be traced to its deploy.
    fn init(release: &'static str) -> Option<Self::Guard>;

    /// Turns logs into reports: an `error!` is reported as an error, lower levels at most as
    /// context for later ones.
    ///
    /// A panic is reported by the service itself, the moment it happens. An `error!` that is only
    /// about a panic marks it with a `panic` field (`error!(panic = %message, "...")`), and must
    /// not be reported as a second error; the log line itself is unaffected.
    fn tracing_layer<S>() -> impl tracing_subscriber::Layer<S> + Send + Sync + 'static
    where
        S: tracing::Subscriber + for<'a> tracing_subscriber::registry::LookupSpan<'a>;

    /// Gives every request a context of its own, timed as a whole.
    fn instrument_router(router: Router) -> Router;

    /// A snapshot of the current context, to take to another thread: what is reported there
    /// belongs to the same request, but changes made there do not flow back.
    fn current_context() -> Self::Context;
    fn run_in_context<R>(context: Self::Context, f: impl FnOnce() -> R) -> R;

    /// Starts timing part of the current context's work, or `None` outside any context.
    fn start_span(
        op: &str,
        description: &str,
        data: &[(&str, serde_json::Value)],
    ) -> Option<Self::Span>;
    fn finish_span(span: Self::Span, status: SpanStatus);

    /// Runs a job in a context of its own: a scheduled run (with its `schedule`, so a missing,
    /// failing or overrunning run can be alerted on) or a one-off (`None`), which continues the
    /// current context's trace. A panic in `job` is caught and recorded as the run failing, then
    /// returned for the caller to log.
    fn run_job<R>(
        name: &str,
        schedule: Option<JobSchedule>,
        job: impl FnOnce() -> R,
    ) -> std::thread::Result<R>;

    /// Marks everything reported for the rest of the request with who made it (see
    /// [`MonitoredUser`]).
    fn set_user(user: &MonitoredUser);

    /// Reports something worth looking at that is not an error, with `data` attached as
    /// structured context rather than in the message (which groups reports).
    fn report_warning(message: &str, data: &[(&str, serde_json::Value)]);
}

/// Starts monitoring; hold the guard for the life of the app. Call it before the database pool
/// is created, so its connections report their queries.
pub fn init(release: &'static str) -> Option<<Active as Monitoring>::Guard> {
    let guard = Active::init(release)?;
    install_query_spans();
    Some(guard)
}

/// See [`Monitoring::tracing_layer`].
pub fn tracing_layer<S>() -> impl tracing_subscriber::Layer<S> + Send + Sync + 'static
where
    S: tracing::Subscriber + for<'a> tracing_subscriber::registry::LookupSpan<'a>,
{
    Active::tracing_layer()
}

/// See [`Monitoring::instrument_router`].
pub fn instrument_router(router: Router) -> Router {
    Active::instrument_router(router)
}

/// See [`Monitoring::current_context`].
pub fn current_context() -> Context {
    Active::current_context()
}

/// See [`Monitoring::run_in_context`].
pub fn run_in_context<R>(context: Context, f: impl FnOnce() -> R) -> R {
    Active::run_in_context(context, f)
}

/// See [`Monitoring::start_span`].
pub fn start_span(op: &str, description: &str, data: &[(&str, serde_json::Value)]) -> Option<Span> {
    Active::start_span(op, description, data)
}

/// See [`Monitoring::finish_span`].
pub fn finish_span(span: Span, status: SpanStatus) {
    Active::finish_span(span, status)
}

/// See [`Monitoring::run_job`].
pub fn run_job<R>(
    name: &str,
    schedule: Option<JobSchedule>,
    job: impl FnOnce() -> R,
) -> std::thread::Result<R> {
    Active::run_job(name, schedule, job)
}

/// Who made the request, as monitoring identifies them: `<kind>:<id>` (`Admin:7`), never
/// a name or email, and unique across kinds (search `Admin:*` to filter by kind). A
/// request extension once the request is authenticated, so the page's own JavaScript errors can
/// be reported as the same user.
#[derive(Clone)]
pub struct MonitoredUser(pub String);

/// Marks everything reported for the rest of the request with who made it (see
/// [`Monitoring::set_user`]), and returns them as monitoring identifies them.
pub fn monitored_user(kind: &str, id: i64) -> MonitoredUser {
    let user = MonitoredUser(format!("{kind}:{id}"));
    Active::set_user(&user);
    user
}

/// See [`Monitoring::report_warning`].
pub fn report_warning(message: &str, data: &[(&str, serde_json::Value)]) {
    Active::report_warning(message, data)
}

/// Reports every Diesel query as a `db.sql.query` span of the current context. Slow-query
/// detection is built from these; without them only a request's total time is known, not which
/// query made it slow.
///
/// Applies to connections established after the call.
fn install_query_spans() {
    diesel::connection::set_default_instrumentation(|| Some(Box::new(QuerySpans::default())))
        .expect("failed to install the Diesel query instrumentation");
}

/// One entry per query in flight on the connection: `None` when it ran outside any context
/// (startup), so each `FinishQuery` still pops the entry its `StartQuery` pushed.
#[derive(Default)]
pub(crate) struct QuerySpans {
    open: Vec<Option<<Active as Monitoring>::Span>>,
}

impl Instrumentation for QuerySpans {
    fn on_connection_event(&mut self, event: InstrumentationEvent<'_>) {
        match event {
            InstrumentationEvent::StartQuery { query, .. } => {
                let sql = query.to_string();
                let span = Active::start_span(
                    "db.sql.query",
                    sql_without_binds(&sql),
                    &[("db.system", "postgresql".into())],
                );
                self.open.push(span);
            }
            InstrumentationEvent::FinishQuery { error, .. } => {
                if let Some(Some(span)) = self.open.pop() {
                    Active::finish_span(
                        span,
                        if error.is_some() {
                            SpanStatus::Error
                        } else {
                            SpanStatus::Ok
                        },
                    );
                }
            }
            _ => {}
        }
    }
}

/// Diesel renders a query as `<sql> -- binds: [...]`. Only the SQL is reported: bind values can
/// hold personal data, and leaving them out is what lets identical queries be grouped.
fn sql_without_binds(rendered: &str) -> &str {
    rendered
        .rsplit_once(" -- binds: ")
        .map_or(rendered, |(sql, _)| sql)
}

#[cfg(test)]
mod tests {
    use super::sql_without_binds;

    #[test]
    fn strips_bind_values() {
        assert_eq!(
            sql_without_binds(
                r#"SELECT "users"."id" FROM "users" WHERE "users"."email" = $1 -- binds: ["secret"]"#
            ),
            r#"SELECT "users"."id" FROM "users" WHERE "users"."email" = $1"#
        );
        assert_eq!(sql_without_binds("SELECT 1"), "SELECT 1");
    }
}
