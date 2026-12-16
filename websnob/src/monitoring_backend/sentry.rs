//! Reporting to Sentry: errors as issues, requests and jobs as transactions (with their queries
//! as spans), scheduled jobs as Crons monitors.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::time::Instant;

use axum::Router;
use axum::body::Body;
use axum::http::Request;
use sentry::protocol::{
    MonitorCheckIn, MonitorCheckInStatus, MonitorConfig, MonitorIntervalUnit, MonitorSchedule,
};
use sentry::{ClientInitGuard, Hub};
use tower::ServiceBuilder;

use super::{IntervalUnit, JobSchedule, MonitoredUser, Monitoring, SpanStatus};
use crate::secrets;

/// The Sentry SDK, for apps whose tests inspect what was reported.
pub use ::sentry as sdk;

pub struct Sentry;

impl Monitoring for Sentry {
    type Guard = ClientInitGuard;
    /// Sentry's hub is thread-local, so it is what has to travel with work to another thread.
    type Context = Arc<Hub>;
    type Span = sentry::Span;

    /// Configured by `SENTRY_DSN`; off while it is empty, as it is in tests.
    fn init(release: &'static str) -> Option<ClientInitGuard> {
        let dsn = secrets::try_get("SENTRY_DSN")?;
        if dsn.is_empty() {
            return None;
        }

        let environment = secrets::env().as_str();

        // No `send_default_pii`: it would attach the `Cookie` and `Authorization` headers, i.e.
        // live session and bearer tokens, to every report. The user is set explicitly instead.
        let options = sentry::ClientOptions::new()
            .release(release)
            .environment(environment)
            .traces_sample_rate(1.0);

        let guard = sentry::init((dsn, options));
        eprintln!("Sentry initialized for environment: {environment}");
        Some(guard)
    }

    /// An `error!` becomes an event, `warn!` and `info!` breadcrumbs on the next one. Sentry's
    /// panic hook reports a panic with its stack trace, so an `error!` with a `panic` field is
    /// only a breadcrumb.
    fn tracing_layer<S>() -> impl tracing_subscriber::Layer<S> + Send + Sync + 'static
    where
        S: tracing::Subscriber + for<'a> tracing_subscriber::registry::LookupSpan<'a>,
    {
        use tracing::Level;
        use tracing_subscriber::Layer;
        use tracing_subscriber::filter::{LevelFilter, filter_fn};

        let is_panic = |metadata: &tracing::Metadata| metadata.fields().field("panic").is_some();
        // The breadcrumbs go first, so the error event that follows them carries them.
        sentry_tracing::SpanLayer::new()
            .with_filter(LevelFilter::INFO)
            .and_then(
                sentry_tracing::BreadcrumbLayer::new().with_filter(filter_fn(move |metadata| {
                    matches!(*metadata.level(), Level::WARN | Level::INFO)
                        || (*metadata.level() == Level::ERROR && is_panic(metadata))
                })),
            )
            .and_then(
                sentry_tracing::ErrorLayer::new().with_filter(filter_fn(move |metadata| {
                    *metadata.level() == Level::ERROR && !is_panic(metadata)
                })),
            )
    }

    /// A hub per request, holding the request's transaction.
    fn instrument_router(router: Router) -> Router {
        router.layer(
            ServiceBuilder::new()
                .layer(sentry::integrations::tower::NewSentryLayer::<Request<Body>>::new_from_top())
                .layer(sentry::integrations::tower::SentryHttpLayer::new().enable_transaction()),
        )
    }

    /// A hub of its own with a copy of the current scope (client, tags, user, current span).
    fn current_context() -> Arc<Hub> {
        Arc::new(Hub::new_from_top(Hub::current()))
    }

    fn run_in_context<R>(context: Arc<Hub>, f: impl FnOnce() -> R) -> R {
        Hub::run(context, f)
    }

    fn start_span(
        op: &str,
        description: &str,
        data: &[(&str, serde_json::Value)],
    ) -> Option<sentry::Span> {
        let parent = sentry::configure_scope(|scope| scope.get_span())?;
        let span = parent.start_child(op, description);
        for (key, value) in data {
            span.set_data(key, value.clone());
        }
        Some(span)
    }

    fn finish_span(span: sentry::Span, status: SpanStatus) {
        span.set_status(span_status(status));
        span.finish();
    }

    /// A transaction in a hub of its own (keeping the current client and tags without writing
    /// to the current scope): `cron` for a scheduled run, `task` for a one-off. With a schedule
    /// it also checks in to Sentry Crons, `in_progress` then `ok` or `error`; the first check-in
    /// creates the monitor.
    fn run_job<R>(
        name: &str,
        schedule: Option<JobSchedule>,
        job: impl FnOnce() -> R,
    ) -> std::thread::Result<R> {
        let slug = monitor_slug(name);
        let schedule = schedule.map(monitor_schedule);
        let check_in_id = sentry::types::Uuid::new_v4();
        if let Some(schedule) = &schedule {
            send_check_in(
                &slug,
                check_in_id,
                MonitorCheckInStatus::InProgress,
                None,
                schedule,
            );
        }

        let op = if schedule.is_some() { "cron" } else { "task" };
        let parent = sentry::configure_scope(|scope| scope.get_span());
        let context = sentry::TransactionContext::continue_from_span(&slug, op, parent);
        let started = Instant::now();
        let result = Hub::run(Arc::new(Hub::new_from_top(Hub::current())), || {
            let transaction = sentry::start_transaction(context);
            sentry::configure_scope(|scope| {
                scope.set_span(Some(transaction.clone().into()));
                scope.set_tag("job", &slug);
            });

            let result = catch_unwind(AssertUnwindSafe(job));

            transaction.set_status(span_status(if result.is_ok() {
                SpanStatus::Ok
            } else {
                SpanStatus::Error
            }));
            transaction.finish();
            result
        });
        let duration = started.elapsed().as_secs_f64();

        if let Some(schedule) = &schedule {
            let status = if result.is_ok() {
                MonitorCheckInStatus::Ok
            } else {
                MonitorCheckInStatus::Error
            };
            send_check_in(&slug, check_in_id, status, Some(duration), schedule);
        }
        result
    }

    /// As the user's id; search `user.id:Admin:*` to filter by kind.
    fn set_user(user: &MonitoredUser) {
        sentry::configure_scope(|scope| {
            scope.set_user(Some(sentry::User {
                id: Some(user.0.clone()),
                ..Default::default()
            }));
        });
    }

    /// `data` goes on the event as extras. A JSON tree survives Sentry's data scrubber better
    /// than a string: the scrubber replaces any string value that merely *contains* a sensitive
    /// word (`auth`, `token`, `secret`, …) with `[Filtered]`, which in a tree only hits the
    /// offending fields.
    fn report_warning(message: &str, data: &[(&str, serde_json::Value)]) {
        sentry::with_scope(
            |scope| {
                for (key, value) in data {
                    scope.set_extra(key, value.clone());
                }
            },
            || sentry::capture_message(message, sentry::Level::Warning),
        );
    }
}

fn span_status(status: SpanStatus) -> sentry::protocol::SpanStatus {
    match status {
        SpanStatus::Ok => sentry::protocol::SpanStatus::Ok,
        SpanStatus::Error => sentry::protocol::SpanStatus::InternalError,
        SpanStatus::TimedOut => sentry::protocol::SpanStatus::DeadlineExceeded,
    }
}

/// Sentry Crons interval schedules; crontab can't express every schedule (every 45 minutes).
fn monitor_schedule(schedule: JobSchedule) -> MonitorSchedule {
    let unit = match schedule.unit {
        IntervalUnit::Minute => MonitorIntervalUnit::Minute,
        IntervalUnit::Hour => MonitorIntervalUnit::Hour,
        IntervalUnit::Day => MonitorIntervalUnit::Day,
        IntervalUnit::Week => MonitorIntervalUnit::Week,
        IntervalUnit::Month => MonitorIntervalUnit::Month,
        IntervalUnit::Year => MonitorIntervalUnit::Year,
    };
    MonitorSchedule::Interval {
        value: schedule.every,
        unit,
    }
}

/// Sentry monitor slugs are lowercase `[a-z0-9-]`, at most 50 characters. A job's name is its
/// function's type path, so the slug is the function name: `find-or-create-all-...`.
fn monitor_slug(name: &str) -> String {
    let function = name.rsplit("::").next().unwrap_or(name);
    let slug: String = function
        .chars()
        .filter_map(|c| match c {
            'a'..='z' | '0'..='9' | '-' => Some(c),
            'A'..='Z' => Some(c.to_ascii_lowercase()),
            '_' => Some('-'),
            _ => None,
        })
        .take(50)
        .collect();
    if slug.is_empty() {
        "job".to_string()
    } else {
        slug
    }
}

fn send_check_in(
    slug: &str,
    check_in_id: sentry::types::Uuid,
    status: MonitorCheckInStatus,
    duration: Option<f64>,
    schedule: &MonitorSchedule,
) {
    let Some(client) = Hub::current().client() else {
        return;
    };
    let check_in = MonitorCheckIn {
        check_in_id,
        monitor_slug: slug.to_string(),
        status,
        environment: client.options().environment.as_ref().map(|e| e.to_string()),
        duration,
        monitor_config: Some(MonitorConfig {
            schedule: schedule.clone(),
            checkin_margin: None,
            max_runtime: None,
            timezone: Some("UTC".to_string()),
            failure_issue_threshold: None,
            recovery_threshold: None,
        }),
    };
    client.send_envelope(check_in.into());
}

/// Reading back what was reported, for tests.
pub mod testing {
    use std::sync::{Arc, Mutex};

    use sentry::SentryFutureExt;

    /// Collects the Sentry events produced while `request` runs, instead of sending them anywhere.
    ///
    /// The router's per-request hub is built from whichever hub is current, so binding one here
    /// is enough to intercept everything the request reports.
    ///
    /// ```ignore
    /// let events = sentry_events(app.post("/api/widgets", payload.into())).await;
    /// assert_eq!(events[0].level, sdk::Level::Warning);
    /// ```
    pub async fn sentry_events<T>(
        request: impl Future<Output = T>,
    ) -> Vec<sentry::protocol::Event<'static>> {
        let (hub, transport) = capturing_hub();
        request.bind_hub(hub).await;
        transport.events()
    }

    /// Like [`sentry_events`], but returning the performance transactions the request produced
    /// (each with its spans, e.g. the `db.sql.query` ones).
    pub async fn sentry_transactions<T>(
        request: impl Future<Output = T>,
    ) -> Vec<sentry::protocol::Transaction<'static>> {
        let (hub, transport) = capturing_hub();
        request.bind_hub(hub).await;
        transport.transactions()
    }

    /// A hub with tracing on whose client hands everything it sends to the returned transport.
    pub fn capturing_hub() -> (Arc<sentry::Hub>, Arc<CapturingTransport>) {
        let transport = Arc::new(CapturingTransport::default());
        let options = sentry::ClientOptions::new()
            .dsn("https://public@sentry.invalid/1")
            .traces_sample_rate(1.0)
            .transport(transport.clone());
        let hub = Arc::new(sentry::Hub::new(
            Some(Arc::new(options.into())),
            Arc::new(sentry::Scope::default()),
        ));
        (hub, transport)
    }

    /// `sentry::test::TestTransport` in miniature, so release builds do not have to carry sentry's
    /// `test` feature just to let tests read back what we sent.
    #[derive(Default)]
    pub struct CapturingTransport(Mutex<Vec<sentry::Envelope>>);

    impl CapturingTransport {
        pub fn events(&self) -> Vec<sentry::protocol::Event<'static>> {
            let envelopes = self.0.lock().unwrap();
            envelopes
                .iter()
                .filter_map(|e| e.event().cloned())
                .collect()
        }

        pub fn transactions(&self) -> Vec<sentry::protocol::Transaction<'static>> {
            let envelopes = self.0.lock().unwrap();
            envelopes
                .iter()
                .flat_map(|e| e.items())
                .filter_map(|item| match item {
                    sentry::protocol::EnvelopeItem::Transaction(t) => Some((**t).clone()),
                    _ => None,
                })
                .collect()
        }

        pub fn check_ins(&self) -> Vec<sentry::protocol::MonitorCheckIn> {
            let envelopes = self.0.lock().unwrap();
            envelopes
                .iter()
                .flat_map(|e| e.items())
                .filter_map(|item| match item {
                    sentry::protocol::EnvelopeItem::MonitorCheckIn(c) => Some(c.clone()),
                    _ => None,
                })
                .collect()
        }
    }

    impl sentry::Transport for CapturingTransport {
        fn send_envelope(&self, envelope: sentry::Envelope) {
            self.0.lock().unwrap().push(envelope);
        }
    }
}

#[cfg(test)]
mod tests;
