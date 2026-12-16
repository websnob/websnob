use std::marker::PhantomData;
use std::ops::{Deref, DerefMut};
use std::sync::{Arc, Mutex, OnceLock};

use axum::body::Body;
use axum::http::{HeaderMap, HeaderName, HeaderValue, Request, Response, StatusCode};
use axum::middleware::{self, Next};
use axum::response::IntoResponse;
use axum::routing::RouterIntoService;
use axum_extra::extract::cookie::{Cookie, CookieJar};
use diesel::Connection;
use diesel::PgConnection;
use diesel::RunQueryDsl;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tower::{Service, ServiceExt};

use axum::Router;

use crate::db::{ConnSlot, ConnSource};
use crate::server::WebsnobState;
use crate::templates::Templates;

// How many tests may run concurrently. Capped to avoid exhausting Postgres
// max_connections (default 100) — each test holds one connection.
const MAX_CONCURRENT_TESTS: usize = 8; // Set to number of CPU cores for max throughput, or 1 for
// easier debugging.

pub trait TestConfigTrait {
    /// The app's state, which the default [`router`](Self::router) builds.
    type State: WebsnobState;

    /// The app's dbmate schema dump, relative to its crate: the test database is rebuilt from it. By convention `../<app>_models/src/schema.sql`.
    fn schema_sql() -> String {
        format!("../{}_models/src/schema.sql", app_name())
    }
    /// The app's router on a test slot's connection, with embedded templates and `localhost` as its domain.
    fn router() -> Router {
        let conn = ConnSource::Slot(Arc::new(Mutex::new(None)));
        Self::State::new(conn, Templates::load_embedded(Self::State::APP)).router("localhost")
    }
    fn seed(conn: &mut PgConnection, index: usize);

    /// Who `app.login(name)` signs in as in test slot `index`: `SignIn::of` one of the accounts `seed` made.
    fn sign_in(conn: &mut PgConnection, index: usize, name: &str) -> crate::session::SignIn;

    /// Headers every request carries: the `Host` and `X-Forwarded-Proto` a proxy adds, which release builds check.
    fn default_headers() -> Vec<(&'static str, &'static str)> {
        vec![("host", "localhost"), ("x-forwarded-proto", "https")]
    }
}

// The app's package name: cargo sets CARGO_PKG_NAME when running tests, and the working directory is the package root.
fn app_name() -> String {
    std::env::var("CARGO_PKG_NAME").unwrap_or_else(|_| {
        let dir = std::env::current_dir().expect("No current directory");
        dir.file_name()
            .expect("Current directory has no name")
            .to_string_lossy()
            .into_owned()
    })
}

/// Chooses the pagesnob request encoding for a test: random by default, or forced via the
/// `PAGESNOB_ENCODING` env var (`json` / `form`) to reproduce a specific run.
fn pick_encoding() -> pagesnob::Encoding {
    match std::env::var("PAGESNOB_ENCODING").ok().as_deref() {
        Some("json") => pagesnob::Encoding::Json,
        Some("form") => pagesnob::Encoding::Form,
        Some(other) => panic!("PAGESNOB_ENCODING must be `json` or `form`, not `{other}`"),
        None if rand::random::<bool>() => pagesnob::Encoding::Json,
        None => pagesnob::Encoding::Form,
    }
}

fn encoding_name(encoding: pagesnob::Encoding) -> &'static str {
    match encoding {
        pagesnob::Encoding::Json => "json",
        pagesnob::Encoding::Form => "form",
    }
}

struct TestHarness {
    pool: Arc<ConnPool>,
    router: Router,
    short_circuit_router: Router,
}

// Only one for the whole test suite (per monomorphization of C)
impl TestHarness {
    fn get<C: TestConfigTrait>() -> &'static Self {
        static INSTANCE: OnceLock<TestHarness> = OnceLock::new();
        INSTANCE.get_or_init(|| {
            // Before anything reads a setting, so no stray WEBSNOB_ENV can point a test run
            // — which truncates tables — at a deployed database.
            crate::secrets::set_env(crate::secrets::Env::Test);
            let pool = Self::create_pool(&C::schema_sql(), C::seed);
            let router = C::router();
            let short_circuit_router = router.clone().route_layer(middleware::from_fn(
                |_req: Request<Body>, _next: Next| async { StatusCode::OK.into_response() },
            ));
            TestHarness {
                pool,
                router,
                short_circuit_router,
            }
        })
    }

    fn create_pool(schema_sql: &str, seed_fn: fn(&mut PgConnection, usize)) -> Arc<ConnPool> {
        let database = crate::db::database();
        crate::db::find_or_create_database(&database);
        let connection_string = database.connection_string();
        crate::db::reset_database_schema(&connection_string, schema_sql);
        ConnPool::new(&connection_string, MAX_CONCURRENT_TESTS, seed_fn)
    }
}

// ── Pre-warmed connection pool ────────────────────────────────────────────

struct Slot {
    conn: ConnSlot,
    index: usize,
}

struct ConnPool {
    slots: Mutex<Vec<Slot>>,
    semaphore: Arc<Semaphore>,
}

impl ConnPool {
    fn new(
        connection_string: &str,
        size: usize,
        seed_fn: fn(&mut PgConnection, usize),
    ) -> Arc<Self> {
        let slots = (0..size)
            .map(|i| {
                let mut conn = PgConnection::establish(connection_string)
                    .expect("Failed to pre-warm test connection");

                seed_fn(&mut conn, i);

                Slot {
                    conn: Arc::new(Mutex::new(Some(conn))),
                    index: i,
                }
            })
            .collect();
        Arc::new(Self {
            slots: Mutex::new(slots),
            semaphore: Arc::new(Semaphore::new(size)),
        })
    }

    async fn checkout(self: &Arc<Self>) -> Lease {
        let permit = self.semaphore.clone().acquire_owned().await.unwrap();
        let slot = self.slots.lock().unwrap().pop().unwrap();
        slot.conn
            .lock()
            .unwrap()
            .as_mut()
            .unwrap()
            .begin_test_transaction()
            .expect("Failed to begin test transaction");
        Lease {
            conn: slot.conn,
            index: slot.index,
            pool: self.clone(),
            _permit: permit,
        }
    }
}

/// A checked-out connection for the lifetime of one test.
/// On drop: ROLLBACKs the test transaction and returns the slot to the pool.
struct Lease {
    conn: ConnSlot,
    index: usize,
    pool: Arc<ConnPool>,
    _permit: OwnedSemaphorePermit,
}

impl Drop for Lease {
    fn drop(&mut self) {
        if let Some(pg) = self.conn.lock().unwrap().as_mut() {
            let _ = diesel::sql_query("ROLLBACK").execute(pg);
        }
        self.pool.slots.lock().unwrap().push(Slot {
            conn: self.conn.clone(),
            index: self.index,
        });
    }
}

// ── TestApp ───────────────────────────────────────────────────────────────

pub struct TestApp<C: TestConfigTrait> {
    app_service: RouterIntoService<Body>,
    pub slot: ConnSlot,
    pub index: usize,
    headers: HeaderMap,
    cookies: CookieJar,
    response: Option<Response<pagesnob::Html>>,
    encoding: pagesnob::Encoding,
    _lease: Lease,
    _marker: PhantomData<C>,
}

// A failing test says which encoding it sent its forms in, so the failure can be repeated.
impl<C: TestConfigTrait> Drop for TestApp<C> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!(
                "This test sent its forms as {0}. Repeat it with PAGESNOB_ENCODING={0}.",
                encoding_name(self.encoding)
            );
        }
    }
}

impl<C: TestConfigTrait> TestApp<C> {
    /// Eagerly initialize the test harness (pool + migrations + seeds).
    /// Call this from a `ctor` to move setup cost out of individual test timers.
    pub fn init() {
        TestHarness::get::<C>();
    }

    pub async fn new() -> Self {
        let test_harness = TestHarness::get::<C>();

        // Exercise both request encodings the browser can send: pick one per test so the whole
        // suite covers the JSON and form-urlencoded server paths. Set `PAGESNOB_ENCODING=json|form`
        // to pin it when reproducing a failure.
        let encoding = pick_encoding();
        pagesnob::set_encoding(encoding);

        let lease = test_harness.pool.checkout().await;
        let slot = lease.conn.clone();
        let index = lease.index;

        Self {
            slot,
            index,
            headers: C::default_headers()
                .into_iter()
                .map(|(name, value)| {
                    (
                        HeaderName::from_static(name),
                        HeaderValue::from_static(value),
                    )
                })
                .collect(),
            cookies: CookieJar::default(),
            response: None,
            encoding,
            app_service: test_harness.router.clone().into_service::<Body>(),
            _lease: lease,
            _marker: PhantomData,
        }
    }

    pub async fn validate_route(path: &str) {
        let test_harness = TestHarness::get::<C>();
        // The headers a proxy adds, so a release build's host and HTTPS checks let the request reach the router.
        let req = C::default_headers()
            .into_iter()
            .fold(Request::builder().uri(path), |req, (name, value)| {
                req.header(name, value)
            })
            .body(Body::empty())
            .unwrap();
        let resp = test_harness
            .short_circuit_router
            .clone()
            .oneshot(req)
            .await
            .unwrap();
        if resp.status() == StatusCode::NOT_FOUND {
            panic!("No route for {}", path);
        }
    }

    pub async fn validate_page_routes(&self) {
        let body = self.body();

        let link_paths = body.links.iter().filter_map(|l| l.href.as_deref());
        let form_paths = body.forms.iter().filter_map(|f| f.url.as_deref());

        for path in link_paths.chain(form_paths) {
            if path.starts_with('/') {
                let without_query = path.split('?').next().unwrap_or(path);
                Self::validate_route(without_query).await;
            }
        }
    }

    /// The test's connection, until the guard is dropped: hold one at a time, so not `f(&mut app.conn(), &g(&mut app))` when `g` takes it too.
    pub fn conn(&self) -> ConnGuard {
        let conn = self.slot.lock().unwrap().take();
        assert!(
            conn.is_some(),
            "app.conn() while the test's connection is in use: an earlier app.conn() guard is still alive, often in the same expression; bind values that need the connection to variables first"
        );
        ConnGuard {
            conn,
            slot: self.slot.clone(),
        }
    }

    /// Signs in as the seeded account `name` (`TestConfigTrait::sign_in`), as its sign-in form would.
    pub fn login(&mut self, name: &str) -> &mut Self {
        let sign_in = C::sign_in(&mut self.conn(), self.index, name);
        self.set_cookie(
            crate::session::COOKIE_NAME,
            &crate::session::cookie_value(sign_in),
        );
        self
    }

    /// The value of the cookie `name` the next request sends, as one copied from the browser would be.
    pub fn cookie(&self, name: &str) -> Option<String> {
        self.cookies.get(name).map(|c| c.value().to_owned())
    }

    pub fn set_cookie(&mut self, name: &str, value: &str) {
        self.cookies = self
            .cookies
            .clone()
            .add(Cookie::new(name.to_owned(), value.to_owned()));
    }

    /// The session the next request sends, to read what the app saved in it.
    pub fn session(&self) -> crate::session::Session {
        let mut headers = HeaderMap::new();
        if let Some(value) = self.cookie_header() {
            headers.insert(axum::http::header::COOKIE, value);
        }
        crate::session::Session::from_headers(&headers)
    }

    pub fn set_header(&mut self, name: impl TryInto<HeaderName>, value: impl TryInto<HeaderValue>) {
        let name = name.try_into().ok().expect("invalid header name");
        let value = value.try_into().ok().expect("invalid header value");
        self.headers.insert(name, value);
    }

    fn persist_cookies(&mut self, headers: &HeaderMap) {
        for value in headers.get_all("set-cookie") {
            if let Ok(s) = value.to_str() {
                if let Ok(cookie) = Cookie::parse(s.to_string()) {
                    if cookie.max_age().is_some_and(|d| d.is_zero()) {
                        self.cookies = self.cookies.clone().remove(cookie);
                    } else {
                        self.cookies = self.cookies.clone().add(cookie);
                    }
                }
            }
        }
    }

    fn cookie_header(&self) -> Option<HeaderValue> {
        let s = self
            .cookies
            .iter()
            .map(|c| format!("{}={}", c.name(), c.value()))
            .collect::<Vec<_>>()
            .join("; ");
        if s.is_empty() {
            None
        } else {
            Some(s.parse().unwrap())
        }
    }

    pub async fn call(&mut self, req: Request<impl Into<Body>>) -> &mut Self {
        let mut next_req: Request<Body> = req.map(Into::into);

        // Handle request with redirect-following and cookie persistence.
        loop {
            // Inject sticky headers and cookies into the outgoing request.
            for (name, value) in &self.headers {
                next_req
                    .headers_mut()
                    .entry(name)
                    .or_insert_with(|| value.clone());
            }
            if let Some(cookie_value) = self.cookie_header() {
                next_req
                    .headers_mut()
                    .insert(HeaderName::from_static("cookie"), cookie_value);
            }

            // Attach the DB connection slot so handlers can access it.
            next_req.extensions_mut().insert(self.slot.clone());

            // Call the app service to get a response.
            let resp = ServiceExt::<Request<Body>>::ready(&mut self.app_service)
                .await
                .unwrap()
                .call(next_req)
                .await
                .unwrap();

            // Merge any Set-Cookie response headers into the persistent jar.
            self.persist_cookies(resp.headers());

            // Follow 3xx redirects
            if resp.status().is_redirection() {
                if let Some(loc) = resp.headers().get("location") {
                    next_req = Request::builder()
                        .uri(loc.to_str().unwrap())
                        .body(Body::empty())
                        .unwrap();
                    continue;
                }
            }

            // Parse the response body as HTML and store the response.
            let (parts, body) = resp.into_parts();
            let bytes = axum::body::to_bytes(body, usize::MAX).await.unwrap();
            let html = pagesnob::parse(std::str::from_utf8(&bytes).unwrap());
            self.response = Some(Response::from_parts(parts, html));
            self.validate_page_routes().await;
            return self;
        }
    }

    pub async fn get(&mut self, uri: &str) -> &mut Self {
        let req = Request::builder().uri(uri).body(Body::empty()).unwrap();
        self.call(req).await
    }

    pub async fn post(&mut self, uri: &str, body: Body) -> &mut Self {
        let req = Request::builder()
            .uri(uri)
            .method("POST")
            .header("content-type", "application/json")
            .body(body)
            .unwrap();
        self.call(req).await
    }

    pub async fn post_form(&mut self, uri: &str, body: &str) -> &mut Self {
        let req = Request::builder()
            .uri(uri)
            .method("POST")
            .header("content-type", "application/x-www-form-urlencoded")
            .body(Body::from(body.to_owned()))
            .unwrap();
        self.call(req).await
    }

    pub async fn put(&mut self, uri: &str, body: Body) -> &mut Self {
        let req = Request::builder()
            .uri(uri)
            .method("PUT")
            .header("content-type", "application/json")
            .body(body)
            .unwrap();
        self.call(req).await
    }

    pub async fn patch(&mut self, uri: &str, body: Body) -> &mut Self {
        let req = Request::builder()
            .uri(uri)
            .method("PATCH")
            .header("content-type", "application/json")
            .body(body)
            .unwrap();
        self.call(req).await
    }

    pub async fn delete(&mut self, uri: &str) -> &mut Self {
        let req = Request::builder()
            .uri(uri)
            .method("DELETE")
            .body(Body::empty())
            .unwrap();
        self.call(req).await
    }

    /// ROLLBACK the current test transaction and BEGIN a fresh one,
    /// reusing the same connection, router, and semaphore permit.
    pub fn reset(&mut self) {
        let mut guard = self.slot.lock().unwrap();
        let pg = guard.as_mut().unwrap();
        diesel::sql_query("ROLLBACK")
            .execute(pg)
            .expect("ROLLBACK failed");
        pg.begin_test_transaction()
            .expect("Failed to begin test transaction");
    }

    // ── Response helpers ──────────────────────────────────────────────

    fn response(&self) -> &Response<pagesnob::Html> {
        self.response
            .as_ref()
            .expect("no response stored; call get/post first")
    }

    fn response_mut(&mut self) -> &mut Response<pagesnob::Html> {
        self.response
            .as_mut()
            .expect("no response stored; call get/post first")
    }

    fn body(&self) -> &pagesnob::Html {
        self.response().body()
    }

    fn body_mut(&mut self) -> &mut pagesnob::Html {
        self.response_mut().body_mut()
    }

    // ── Delegated read-only methods ───────────────────────────────────

    pub fn status(&self) -> StatusCode {
        self.response().status()
    }

    pub fn has_text(&self, needle: &str) -> bool {
        self.body().has_text(needle)
    }

    pub fn has_link(&self, inner_text: &str) -> bool {
        self.body().has_link(inner_text)
    }

    pub fn has_button(&self, inner_text: &str) -> bool {
        self.body().has_button(inner_text)
    }

    pub fn has_input(&self, name: &str) -> bool {
        self.body().has_input(name)
    }

    pub fn input_value(&self, name: &str) -> Option<&str> {
        self.body().input_value(name)
    }

    pub fn input_value_with_id(&self, id: &str) -> Option<&str> {
        self.body().input_value_with_id(id)
    }

    pub fn text(&self) -> &str {
        self.body().text()
    }

    pub fn json(&self) -> serde_json::Value {
        self.body().json()
    }

    // ── Delegated mutating methods ────────────────────────────────────

    pub fn fill_input(&mut self, name: &str, value: &str) -> &mut Self {
        self.body_mut().fill_input(name, value);
        self
    }

    pub fn attach_file(&mut self, name: &str, contents: &str) -> &mut Self {
        self.body_mut().attach_file(name, contents);
        self
    }

    pub fn fill_input_with_id(&mut self, id: &str, value: &str) -> &mut Self {
        self.body_mut().fill_input_with_id(id, value);
        self
    }

    pub fn select_option(&mut self, name: &str, value: &str) -> &mut Self {
        self.body_mut().select_option(name, value);
        self
    }

    pub fn check_checkbox(&mut self, name: &str) -> &mut Self {
        self.body_mut().check_checkbox(name);
        self
    }

    pub fn uncheck_checkbox(&mut self, name: &str) -> &mut Self {
        self.body_mut().uncheck_checkbox(name);
        self
    }

    pub fn check_checkbox_value(&mut self, name: &str, value: &str) -> &mut Self {
        self.body_mut().check_checkbox_value(name, value);
        self
    }

    pub fn uncheck_checkbox_value(&mut self, name: &str, value: &str) -> &mut Self {
        self.body_mut().uncheck_checkbox_value(name, value);
        self
    }

    pub fn add_input(&mut self, form_id: &str, name: &str, value: &str) -> &mut Self {
        self.body_mut().add_input(form_id, name, value);
        self
    }

    pub fn add_number_input(&mut self, form_id: &str, name: &str, value: &str) -> &mut Self {
        self.body_mut().add_number_input(form_id, name, value);
        self
    }

    pub fn add_time_input(&mut self, form_id: &str, name: &str, value: &str) -> &mut Self {
        self.body_mut().add_time_input(form_id, name, value);
        self
    }

    pub fn add_checkbox(
        &mut self,
        form_id: &str,
        name: &str,
        value: &str,
        checked: bool,
    ) -> &mut Self {
        self.body_mut().add_checkbox(form_id, name, value, checked);
        self
    }

    pub fn remove_input(&mut self, name: &str) -> &mut Self {
        self.body_mut().remove_input(name);
        self
    }

    // ── Delegated action methods ──────────────────────────────────────

    pub async fn click_button(&mut self, inner_text: &str) -> &mut Self {
        let req = self.body().click_button(inner_text);
        self.call(req).await
    }

    pub async fn click_button_with_id(&mut self, id: &str) -> &mut Self {
        let req = self.body().click_button_with_id(id);
        self.call(req).await
    }

    pub async fn click_link(&mut self, inner_text: &str) -> &mut Self {
        let req = self.body().click_link(inner_text);
        self.call(req).await
    }
}

/// Guard that takes the connection out of the slot and returns it on drop.
pub struct ConnGuard {
    conn: Option<PgConnection>,
    slot: ConnSlot,
}

impl Deref for ConnGuard {
    type Target = PgConnection;
    fn deref(&self) -> &PgConnection {
        self.conn.as_ref().unwrap()
    }
}

impl DerefMut for ConnGuard {
    fn deref_mut(&mut self) -> &mut PgConnection {
        self.conn.as_mut().unwrap()
    }
}

impl Drop for ConnGuard {
    fn drop(&mut self) {
        *self.slot.lock().unwrap() = self.conn.take();
    }
}
