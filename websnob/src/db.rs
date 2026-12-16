use std::ops::{Deref, DerefMut};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::{FromRef, FromRequestParts};
use axum::http::request::Parts;
use deadpool::Runtime;
use deadpool::managed::{
    Manager, Metrics, Object, Pool, PoolError, RecycleError, RecycleResult, TimeoutType,
};
use diesel::PgConnection;
use diesel::connection::{AnsiTransactionManager, TransactionManager};
use diesel::prelude::*;

use crate::error::WebsnobError;
use crate::monitoring_backend::{self, SpanStatus};
pub use crate::secrets::database::Database;

const POOL_SIZE: usize = 8;

/// How long a request waits for a free connection before it fails. With only `POOL_SIZE`
/// connections a queue forms under load; without a limit the request would wait until the 30s
/// request timeout and end as a 503 nobody hears about, instead of a reported error.
const POOL_WAIT_TIMEOUT: Duration = Duration::from_secs(8);

/// How long Postgres lets one statement on a pooled connection run before cancelling it. A handler
/// on the blocking pool cannot be cancelled, so without this a slow query runs on after its request
/// has timed out, holding one of the `POOL_SIZE` connections and reported nowhere. Cancelled, it
/// fails as an internal error naming the query, and its connection is freed. Shorter than the
/// request timeout less the pool wait, so a single slow query fails before its request does.
///
/// Jobs (`schedule`) connect on their own, without this limit.
const STATEMENT_TIMEOUT: Duration = Duration::from_secs(20);

/// How long a pooled connection may sit unused before its next checkout pings it, the window in which a restart or a dropped socket goes unnoticed.
const PING_AFTER_IDLE: Duration = Duration::from_secs(30);

const _: () = assert!(
    POOL_WAIT_TIMEOUT.as_secs() + STATEMENT_TIMEOUT.as_secs()
        < crate::middlewares::REQUEST_TIMEOUT.as_secs()
);

// ── Connection pool ───────────────────────────────────────────────────────────

pub struct PgManager {
    pub url: String,
    pub statement_timeout: Duration,
}

impl Manager for PgManager {
    type Type = PgConnection;
    type Error = String;

    async fn create(&self) -> Result<PgConnection, String> {
        use diesel::connection::SimpleConnection;
        let mut conn = PgConnection::establish(&self.url).map_err(|e| e.to_string())?;
        conn.batch_execute(&format!(
            "SET statement_timeout = {}",
            self.statement_timeout.as_millis()
        ))
        .map_err(|e| e.to_string())?;
        Ok(conn)
    }

    async fn recycle(&self, conn: &mut PgConnection, metrics: &Metrics) -> RecycleResult<String> {
        // A handler that panicked inside `transaction()` returns its connection with the transaction open, which would swallow later requests' writes.
        if AnsiTransactionManager::is_broken_transaction_manager(conn) {
            return Err(RecycleError::message(
                "connection was returned inside a transaction",
            ));
        }
        // A recently used connection is almost always alive, so it skips the round trip.
        if metrics.last_used() < PING_AFTER_IDLE {
            return Ok(());
        }
        diesel::sql_query("SELECT 1")
            .execute(conn)
            .map(|_| ())
            .map_err(|e| RecycleError::Backend(e.to_string()))
    }
}

pub type DbPool = Pool<PgManager>;

pub fn create_pool(connection_string: &str) -> DbPool {
    build_pool(connection_string, POOL_SIZE, POOL_WAIT_TIMEOUT)
}

pub(crate) fn build_pool(
    connection_string: &str,
    max_size: usize,
    wait_timeout: Duration,
) -> DbPool {
    Pool::builder(PgManager {
        url: connection_string.to_string(),
        statement_timeout: STATEMENT_TIMEOUT,
    })
    .max_size(max_size)
    .wait_timeout(Some(wait_timeout))
    .runtime(Runtime::Tokio1)
    .build()
    .unwrap()
}

// ── Database setup ────────────────────────────────────────────────────────────

/// The app's database, from its `DATABASE_*` settings.
pub fn database() -> Database {
    Database::from_settings(crate::secrets::try_get).unwrap_or_else(|e| {
        panic!(
            "{e} in secrets.encrypted (environment `{}`)",
            crate::secrets::env()
        )
    })
}

pub fn find_or_create_database(database: &Database) {
    let db_name = database.name.as_str();
    let mut conn = PgConnection::establish(&database.named("postgres").connection_string())
        .expect("Failed to connect to postgres maintenance database");

    #[derive(QueryableByName)]
    struct Exists {
        #[diesel(sql_type = diesel::sql_types::Bool)]
        exists: bool,
    }

    let already_exists =
        diesel::sql_query("SELECT EXISTS(SELECT 1 FROM pg_catalog.pg_database WHERE datname = $1)")
            .bind::<diesel::sql_types::Text, _>(db_name)
            .get_result::<Exists>(&mut conn)
            .expect("Failed to query pg_database")
            .exists;

    if !already_exists {
        diesel::sql_query(format!("CREATE DATABASE \"{db_name}\""))
            .execute(&mut conn)
            .unwrap_or_else(|e| panic!("Failed to create database \"{db_name}\": {e}"));
        println!("Created database \"{db_name}\"");
    }
}

/// The `main` of an app's `seed` binary: runs `seed` on the dev database, and refuses in release builds. Run `websnob reset` first to start from an empty schema.
pub fn seed_main(seed: fn(&mut PgConnection)) {
    if !cfg!(debug_assertions) {
        eprintln!(
            "The dev seed only runs in debug builds, so it can never touch a production database."
        );
        std::process::exit(1);
    }
    let mut conn = PgConnection::establish(&database().connection_string())
        .expect("Failed to connect to database");
    seed(&mut conn);
}

/// Loads `schema_path` into the database if dbmate has never touched it (no `schema_migrations` table), as when the dev server has just created it.
pub fn load_schema_if_empty(connection_string: &str, schema_path: &str) {
    #[derive(QueryableByName)]
    struct Loaded {
        #[diesel(sql_type = diesel::sql_types::Bool)]
        loaded: bool,
    }

    let mut conn =
        PgConnection::establish(connection_string).expect("Failed to connect to database");
    let loaded =
        diesel::sql_query("SELECT to_regclass('public.schema_migrations') IS NOT NULL AS loaded")
            .get_result::<Loaded>(&mut conn)
            .expect("Failed to look for schema_migrations")
            .loaded;
    if loaded {
        return;
    }
    if !std::path::Path::new(schema_path).is_file() {
        println!("The database is empty and there is no {schema_path} to load: run dbmate up");
        return;
    }
    reset_database_schema(connection_string, schema_path);
    println!("Loaded {schema_path} into the empty database");
}

/// Drops and recreates the `public` schema as `initdb` makes it, so that dbmate's dump of the database doesn't change.
pub const RECREATE_PUBLIC_SCHEMA: &str = "DROP SCHEMA public CASCADE; CREATE SCHEMA public; \
    ALTER SCHEMA public OWNER TO pg_database_owner; GRANT USAGE ON SCHEMA public TO PUBLIC; \
    COMMENT ON SCHEMA public IS 'standard public schema';";

pub fn reset_database_schema(connection_string: &str, schema_path: &str) {
    use diesel::connection::SimpleConnection;
    let schema = std::fs::read_to_string(schema_path)
        .unwrap_or_else(|_| panic!("Failed to read {schema_path}"));
    let cleaned: String = schema
        .lines()
        .filter(|line| !line.starts_with('\\'))
        .filter(|line| !line.starts_with("SET transaction_timeout"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut conn =
        PgConnection::establish(connection_string).expect("Failed to connect to database");
    conn.batch_execute(RECREATE_PUBLIC_SCHEMA)
        .expect("Failed to reset database schema");
    conn.batch_execute(&cleaned)
        .expect("Failed to load schema.sql into database");
}

// ── Connection source ─────────────────────────────────────────────────────────

/// A slot that holds a single `PgConnection` shared between the test body and
/// the Axum handler.  `Some` when idle, `None` while a handler has checked it out.
pub type ConnSlot = Arc<Mutex<Option<PgConnection>>>;

/// Where handlers obtain a `PgConnection`.
#[derive(Clone)]
pub enum ConnSource {
    Pool(DbPool),
    Slot(ConnSlot),
}

// ── Axum extractor ────────────────────────────────────────────────────────────

/// Axum extractor that provides a `PgConnection` to handlers.
/// Handlers declare `mut conn: DbConn` and use `&mut *conn` with Diesel.
///
/// `Prod` checks out from the deadpool.  `Test` borrows from a `ConnSlot` —
/// the connection is moved out of the slot for the request and returned on drop.
pub enum DbConn {
    Prod(Object<PgManager>),
    Test {
        conn: Option<PgConnection>,
        slot: ConnSlot,
    },
}

impl Deref for DbConn {
    type Target = PgConnection;
    fn deref(&self) -> &PgConnection {
        match self {
            DbConn::Prod(obj) => obj,
            DbConn::Test { conn, .. } => conn.as_ref().unwrap(),
        }
    }
}

impl DerefMut for DbConn {
    fn deref_mut(&mut self) -> &mut PgConnection {
        match self {
            DbConn::Prod(obj) => obj,
            DbConn::Test { conn, .. } => conn.as_mut().unwrap(),
        }
    }
}

impl Drop for DbConn {
    fn drop(&mut self) {
        if let DbConn::Test { conn, slot } = self {
            // Return the connection to the slot so the next request in this
            // test (or the test body itself) can use it.
            *slot.lock().unwrap() = conn.take();
        }
        // Prod: Object<PgManager> returns to the pool automatically on drop.
    }
}

impl DbConn {
    pub async fn acquire(source: &ConnSource) -> Result<Self, WebsnobError> {
        match source {
            ConnSource::Slot(slot) => {
                let conn = slot.lock().unwrap().take();
                Ok(DbConn::Test {
                    conn,
                    slot: slot.clone(),
                })
            }
            ConnSource::Pool(pool) => {
                let result = checkout_span(pool, pool.get()).await;
                result.map(DbConn::Prod).map_err(|e| {
                    let (msg, hint) = match e {
                        PoolError::Timeout(TimeoutType::Wait) => (
                            format!(
                                "timed out after {:?} waiting for a database connection",
                                pool.timeouts().wait.unwrap_or_default()
                            ),
                            Some(format!(
                                "all {} pooled connections stayed busy",
                                pool.status().max_size
                            )),
                        ),
                        e => (e.to_string(), None),
                    };
                    WebsnobError::Internal {
                        msg,
                        hint,
                        backtrace: std::backtrace::Backtrace::force_capture(),
                    }
                })
            }
        }
    }
}

/// Times a pool checkout as a `pool.acquire` span of the request, with the pool's state when the
/// wait began, so time spent queueing for one of the few connections shows in the trace instead
/// of as an unexplained gap.
///
/// Deliberately not a `db.*` op: query views list every `db` span as a query.
async fn checkout_span<T, E>(
    pool: &DbPool,
    checkout: impl Future<Output = Result<T, PoolError<E>>>,
) -> Result<T, PoolError<E>> {
    let status = pool.status();
    let Some(span) = monitoring_backend::start_span(
        "pool.acquire",
        "acquire database connection",
        &[
            ("pool.max_size", status.max_size.into()),
            ("pool.size", status.size.into()),
            ("pool.available", status.available.into()),
            ("pool.waiting", status.waiting.into()),
        ],
    ) else {
        return checkout.await;
    };

    let result = checkout.await;

    let status = match &result {
        Ok(_) => SpanStatus::Ok,
        Err(PoolError::Timeout(_)) => SpanStatus::TimedOut,
        Err(_) => SpanStatus::Error,
    };
    monitoring_backend::finish_span(span, status);
    result
}

/// A connection a middleware has finished with, left in the request for its handler to save a second checkout.
#[derive(Clone)]
struct HandedOver(Arc<Mutex<Option<DbConn>>>);

impl DbConn {
    /// Leaves this connection for the request's `DbConn` extractor instead of returning it to the pool.
    pub fn hand_over(self, req: &mut axum::extract::Request) {
        req.extensions_mut()
            .insert(HandedOver(Arc::new(Mutex::new(Some(self)))));
    }
}

impl<S> FromRequestParts<S> for DbConn
where
    ConnSource: FromRef<S>,
    S: Send + Sync,
{
    type Rejection = WebsnobError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let handed_over = parts
            .extensions
            .get::<HandedOver>()
            .and_then(|h| h.0.lock().unwrap().take());
        if let Some(conn) = handed_over {
            return Ok(conn);
        }
        let source = match parts.extensions.get::<ConnSlot>() {
            Some(slot) => ConnSource::Slot(slot.clone()),
            None => ConnSource::from_ref(state),
        };
        Self::acquire(&source).await
    }
}

/// Runs `work` as a background job, hiding the prod/test connection strategy
/// behind one call:
///
/// - **Prod** (`ConnSource::Pool`): spawns a new OS thread with its own,
///   independent `PgConnection` — detached from the request's connection, so
///   a slow job doesn't hold one of the pool's connections and can outlive
///   the request/response cycle. A one-off job (`schedule::run_once`), so it
///   is logged and monitored like a scheduled one, under `name`.
/// - **Test** (`ConnSource::Slot`): runs `work` inline, synchronously, on the
///   *same* connection/transaction as the current request. The job's writes
///   participate in — and are rolled back with — the test's own transaction,
///   and are immediately visible to the test's own assertions, so tests don't
///   need real, cross-connection-visible commits or manual cleanup.
pub fn run_in_background<F>(source: &ConnSource, conn: &mut DbConn, name: &str, work: F)
where
    F: FnOnce(&mut PgConnection) + Send + 'static,
{
    match source {
        ConnSource::Pool(pool) => crate::schedule::run_once(name, &pool.manager().url, work),
        ConnSource::Slot(_) => work(&mut *conn),
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use deadpool::managed::Manager;
    use diesel::prelude::*;

    use diesel::connection::{AnsiTransactionManager, TransactionManager};

    use super::{ConnSource, DbConn, PgManager, build_pool};
    use crate::error::WebsnobError;

    #[test]
    fn test_a_pooled_connection_cancels_a_statement_that_runs_too_long() {
        crate::secrets::set_env(crate::secrets::Env::Test);
        let database = crate::db::database();
        crate::db::find_or_create_database(&database);
        let url = database.connection_string();
        let manager = PgManager {
            url,
            statement_timeout: Duration::from_millis(100),
        };

        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let mut conn = runtime.block_on(manager.create()).unwrap();
        let error = diesel::sql_query("SELECT pg_sleep(5)")
            .execute(&mut conn)
            .unwrap_err();

        assert!(
            error.to_string().contains("statement timeout"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn test_running_out_of_connections_times_out_with_an_internal_error() {
        crate::secrets::set_env(crate::secrets::Env::Test);
        let database = crate::db::database();
        crate::db::find_or_create_database(&database);
        let url = database.connection_string();
        let source = ConnSource::Pool(build_pool(&url, 1, Duration::from_millis(100)));

        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        let error = runtime.block_on(async {
            let _held = DbConn::acquire(&source).await.unwrap();
            DbConn::acquire(&source)
                .await
                .err()
                .expect("the checkout should time out")
        });

        match error {
            WebsnobError::Internal { msg, .. } => {
                assert_eq!(
                    msg,
                    "timed out after 100ms waiting for a database connection"
                )
            }
            other => panic!("expected an internal error, got {other:?}"),
        }
    }

    #[test]
    fn test_a_connection_left_inside_a_transaction_is_not_reused() {
        crate::secrets::set_env(crate::secrets::Env::Test);
        let database = crate::db::database();
        crate::db::find_or_create_database(&database);
        let url = database.connection_string();
        let source = ConnSource::Pool(build_pool(&url, 1, Duration::from_secs(1)));

        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        runtime.block_on(async {
            let mut conn = DbConn::acquire(&source).await.unwrap();
            let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let _ = (*conn).transaction::<(), diesel::result::Error, _>(|_| {
                    panic!("inside a transaction")
                });
            }));
            assert!(panicked.is_err());
            drop(conn);

            let mut conn = DbConn::acquire(&source).await.unwrap();
            let depth = AnsiTransactionManager::transaction_manager_status_mut(&mut *conn)
                .transaction_depth()
                .unwrap();
            assert_eq!(
                depth, None,
                "the next checkout inherited the open transaction"
            );
        });
    }

    #[test]
    fn test_load_schema_if_empty_loads_a_new_database_once() {
        crate::secrets::set_env(crate::secrets::Env::Test);
        let name = format!("websnob_load_schema_{}", std::process::id());
        let database = crate::db::database().named(&name);
        let url = database.connection_string();
        let schema = std::env::temp_dir().join(format!("{name}.sql"));
        std::fs::write(
            &schema,
            "CREATE TABLE schema_migrations (version TEXT);\nCREATE TABLE things (id INT);\n",
        )
        .unwrap();
        crate::db::find_or_create_database(&database);

        crate::db::load_schema_if_empty(&url, schema.to_str().unwrap());
        let mut conn = PgConnection::establish(&url).unwrap();
        diesel::sql_query("INSERT INTO things VALUES (1)")
            .execute(&mut conn)
            .unwrap();
        crate::db::load_schema_if_empty(&url, schema.to_str().unwrap());
        let kept = diesel::sql_query("SELECT 1 FROM things")
            .execute(&mut conn)
            .unwrap();

        drop(conn);
        let mut admin =
            PgConnection::establish(&database.named("postgres").connection_string()).unwrap();
        diesel::sql_query(format!("DROP DATABASE \"{name}\""))
            .execute(&mut admin)
            .unwrap();
        std::fs::remove_file(&schema).unwrap();
        assert_eq!(
            kept, 1,
            "the second call reloaded the schema over existing data"
        );
    }
}
