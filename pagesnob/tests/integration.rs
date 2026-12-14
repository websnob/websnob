use http::{Request, Response, StatusCode};

// ── Fake web app ──────────────────────────────────────────────────────

fn app(req: Request<String>) -> Response<String> {
    match (req.method().as_str(), req.uri().path()) {
        ("GET", "/login") => Response::builder()
            .status(200)
            .body(
                r#"<html><body>
                    <h1>Login</h1>
                    <form id="login-form" action="/login" method="POST">
                        <input id="email" name="email" />
                        <input id="password" name="password" />
                        <button>Sign In</button>
                    </form>
                    <a href="/register">Create account</a>
                </body></html>"#
                    .to_string(),
            )
            .unwrap(),

        ("POST", "/login") => {
            let body: serde_json::Value = serde_json::from_str(req.body()).unwrap_or_default();
            if body["email"] == "user@test.com" && body["password"] == "secret123" {
                Response::builder()
                    .status(303)
                    .header("location", "/dashboard")
                    .body(String::new())
                    .unwrap()
            } else {
                Response::builder()
                    .status(200)
                    .body(
                        r#"<html><body>
                        <p>Invalid credentials</p>
                        <form id="login-form" action="/login" method="POST">
                            <input name="email" /><input name="password" />
                            <button>Sign In</button>
                        </form>
                    </body></html>"#
                            .to_string(),
                    )
                    .unwrap()
            }
        }

        ("GET", "/dashboard") => Response::builder()
            .status(200)
            .body(
                r#"<html><body>
                    <h1>Dashboard</h1>
                    <p>Welcome, user@test.com!</p>
                    <a href="/settings">Settings</a>
                    <a href="/logout">Log out</a>
                </body></html>"#
                    .to_string(),
            )
            .unwrap(),

        ("GET", "/settings") => Response::builder()
            .status(200)
            .body(
                r#"<html><body>
                    <h1>Settings</h1>
                    <form id="profile" action="/settings" method="POST">
                        <input name="display_name" value="Alice" />
                        <textarea name="bio">Hello, I am Alice.</textarea>
                        <select name="theme">
                            <option value="light">Light</option>
                            <option value="dark" selected>Dark</option>
                            <option value="system">System</option>
                        </select>
                        <select name="lang">
                            <option value="en">English</option>
                            <option value="es">Spanish</option>
                            <option value="fr">French</option>
                        </select>
                        <button>Save</button>
                    </form>
                    <a href="/dashboard">Back</a>
                </body></html>"#
                    .to_string(),
            )
            .unwrap(),

        ("POST", "/settings") => Response::builder()
            .status(303)
            .header("location", "/settings")
            .body(String::new())
            .unwrap(),

        ("GET", "/search") => {
            let query = req.uri().query().unwrap_or("");
            let results = if query.contains("q=rust") {
                r#"<ul>
                    <li><a href="/article/1">Rust Programming</a></li>
                    <li><a href="/article/2">Rust vs Go</a></li>
                    <li><a href="/article/3">Getting Started with Rust</a></li>
                </ul>"#
            } else {
                "<p>No results found</p>"
            };
            Response::builder()
                .status(200)
                .body(format!(
                    r#"<html><body>
                    <h1>Search</h1>
                    <form id="search" action="/search" method="GET">
                        <input name="q" />
                        <button>Search</button>
                    </form>
                    {results}
                </body></html>"#
                ))
                .unwrap()
        }

        ("GET", "/register") => Response::builder()
            .status(200)
            .body(
                r#"<html><body>
                    <h1>Register</h1>
                    <form id="register-form" action="/register" method="POST">
                        <input name="username" />
                        <input name="email" />
                        <input name="password" />
                        <input name="password_confirm" />
                        <select name="role">
                            <option value="user">User</option>
                            <option value="admin">Admin</option>
                        </select>
                        <textarea name="about"></textarea>
                        <button>Register</button>
                    </form>
                    <a href="/login">Already have an account?</a>
                </body></html>"#
                    .to_string(),
            )
            .unwrap(),

        ("POST", "/register") => {
            let body: serde_json::Value = serde_json::from_str(req.body()).unwrap_or_default();
            let non_empty = |key: &str| body[key].as_str().is_some_and(|s| !s.is_empty());
            if non_empty("username") && non_empty("email") && non_empty("password") {
                Response::builder()
                    .status(303)
                    .header("location", "/login")
                    .body(String::new())
                    .unwrap()
            } else {
                Response::builder()
                    .status(422)
                    .body("<html><body><p>Missing required fields</p></body></html>".to_string())
                    .unwrap()
            }
        }

        _ => Response::builder()
            .status(404)
            .body("<html><body><h1>Not Found</h1></body></html>".to_string())
            .unwrap(),
    }
}

fn get(uri: &str) -> Request<String> {
    Request::builder()
        .method("GET")
        .uri(uri)
        .body(String::new())
        .unwrap()
}

fn call(req: Request<String>) -> (Response<String>, pagesnob::Html) {
    let resp = app(req);
    let (parts, body) = resp.into_parts();
    let html = pagesnob::parse(&body);
    (Response::from_parts(parts, body), html)
}

// ── Login flow tests ──────────────────────────────────────────────────

#[test]
fn full_login_flow() {
    let (resp, mut html) = call(get("/login"));
    assert_eq!(resp.status(), StatusCode::OK);

    assert!(html.has_text("Login"));
    assert!(html.has_link("Create account"));
    assert!(html.has_button("Sign In"));
    assert!(html.has_input("email"));
    assert!(html.has_input("password"));

    html.fill_input("email", "user@test.com");
    html.fill_input("password", "secret123");
    let req = html.click_button("Sign In");
    assert_eq!(req.method(), "POST");
    assert_eq!(req.uri(), "/login");

    let resp = app(req);
    assert_eq!(resp.status(), StatusCode::SEE_OTHER);
    let location = resp.headers().get("location").unwrap().to_str().unwrap();

    let (resp, html) = call(get(location));
    assert_eq!(resp.status(), StatusCode::OK);

    assert!(html.has_text("Welcome"));
    assert!(html.has_text("user@test.com"));
    assert!(html.has_link("Settings"));
    assert!(html.has_link("Log out"));
}

#[test]
fn login_with_bad_credentials() {
    let (_, mut html) = call(get("/login"));

    html.fill_input("email", "wrong@test.com");
    html.fill_input("password", "bad");
    let req = html.click_button("Sign In");

    let (resp, html) = call(req);
    assert_eq!(resp.status(), StatusCode::OK);
    assert!(html.has_text("Invalid credentials"));
}

// ── Navigation tests ──────────────────────────────────────────────────

#[test]
fn navigate_via_link() {
    let (_, html) = call(get("/login"));

    let req = html.click_link("Create account");
    assert_eq!(req.method(), "GET");
    assert_eq!(req.uri(), "/register");
}

#[test]
fn page_not_found() {
    let (resp, html) = call(get("/nope"));
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
    assert!(html.has_text("Not Found"));
}

#[test]
fn multi_hop_navigation() {
    // login -> register -> login
    let (_, html) = call(get("/login"));
    let req = html.click_link("Create account");

    let (_, html) = call(req);
    assert!(html.has_text("Register"));
    let req = html.click_link("Already have an account?");

    let (_, html) = call(req);
    assert!(html.has_text("Login"));
}

// ── Settings page (textarea + select) ─────────────────────────────────

#[test]
fn settings_page_has_all_elements() {
    let (_, html) = call(get("/settings"));

    assert!(html.has_text("Settings"));
    assert!(html.has_input("display_name"));
    assert!(html.has_input("bio"));
    assert!(html.has_button("Save"));
    assert!(html.has_link("Back"));

    assert_eq!(html.input_value("display_name"), Some("Alice"));
    assert_eq!(html.input_value("bio"), Some("Hello, I am Alice."));

    assert_eq!(html.selects.len(), 2);
    let theme = &html.selects[0];
    assert_eq!(theme.name.as_deref(), Some("theme"));
    assert!(!theme.options[0].selected); // light
    assert!(theme.options[1].selected); // dark (explicit selected attr)
    assert!(!theme.options[2].selected); // system
}

#[test]
fn settings_change_select_and_submit() {
    let (_, mut html) = call(get("/settings"));

    html.select_option("theme", "System");
    html.select_option("lang", "French");
    html.fill_input("display_name", "Bob");
    html.fill_input("bio", "New bio");

    let req = html.click_button("Save");
    assert_eq!(req.method(), "POST");
    assert_eq!(req.uri(), "/settings");

    let body: serde_json::Value = serde_json::from_str(req.body()).unwrap();
    assert_eq!(body["display_name"], "Bob");
    assert_eq!(body["bio"], "New bio");
    assert_eq!(body["theme"], "system");
    assert_eq!(body["lang"], "fr");
}

#[test]
fn settings_default_select_value_in_submission() {
    // lang has no explicit `selected`, so first option ("en") is default
    let (_, html) = call(get("/settings"));

    let lang = &html.selects[1];
    assert_eq!(lang.name.as_deref(), Some("lang"));
    assert!(lang.options[0].selected); // "en" defaulted
    assert!(!lang.options[1].selected);

    let req = html.click_button("Save");
    let body: serde_json::Value = serde_json::from_str(req.body()).unwrap();
    assert_eq!(body["lang"], "en");
}

// ── Search (GET form submission) ──────────────────────────────────────

#[test]
fn search_form_submits_as_get_with_query_string() {
    let (_, mut html) = call(get("/search"));
    assert!(html.has_text("Search"));

    html.fill_input("q", "rust");
    let req = html.click_button("Search");
    assert_eq!(req.method(), "GET");
    assert_eq!(req.uri(), "/search?q=rust");

    let (_, html) = call(req);
    assert!(html.has_link("Rust Programming"));
    assert!(html.has_link("Rust vs Go"));
    assert!(html.has_link("Getting Started with Rust"));
    assert_eq!(html.links.len(), 3);
}

#[test]
fn search_empty_query() {
    let (_, html) = call(get("/search"));

    // Submit without filling in — empty query
    let req = html.click_button("Search");
    assert_eq!(req.uri(), "/search?q=");

    let (_, html) = call(req);
    assert!(html.has_text("No results found"));
}

#[test]
fn search_then_click_result() {
    let (_, mut html) = call(get("/search"));
    html.fill_input("q", "rust");
    let req = html.click_button("Search");

    let (_, html) = call(req);
    let req = html.click_link("Rust Programming");
    assert_eq!(req.method(), "GET");
    assert_eq!(req.uri(), "/article/1");
}

// ── Registration (multi-field + textarea + select) ────────────────────

#[test]
fn registration_full_flow() {
    let (resp, mut html) = call(get("/register"));
    assert_eq!(resp.status(), StatusCode::OK);

    assert!(html.has_text("Register"));
    assert!(html.has_input("username"));
    assert!(html.has_input("email"));
    assert!(html.has_input("password"));
    assert!(html.has_input("password_confirm"));
    assert!(html.has_input("about")); // textarea
    assert_eq!(html.selects.len(), 1);

    html.fill_input("username", "alice");
    html.fill_input("email", "alice@example.com");
    html.fill_input("password", "s3cret!");
    html.fill_input("password_confirm", "s3cret!");
    html.fill_input("about", "I like Rust");
    html.select_option("role", "Admin");

    let req = html.click_button("Register");
    assert_eq!(req.method(), "POST");
    assert_eq!(req.uri(), "/register");

    let body: serde_json::Value = serde_json::from_str(req.body()).unwrap();
    assert_eq!(body["username"], "alice");
    assert_eq!(body["email"], "alice@example.com");
    assert_eq!(body["password"], "s3cret!");
    assert_eq!(body["about"], "I like Rust");
    assert_eq!(body["role"], "admin");

    // Should redirect to login on success
    let resp = app(req);
    assert_eq!(resp.status(), StatusCode::SEE_OTHER);
    assert_eq!(
        resp.headers().get("location").unwrap().to_str().unwrap(),
        "/login"
    );
}

// ── Large document parsing ────────────────────────────────────────────

#[test]
fn parse_large_document() {
    let mut body = String::from("<html><body><h1>Big Page</h1><nav>");
    for i in 0..200 {
        body.push_str(&format!(
            r#"<a href="/page/{i}" class="nav-link" id="link-{i}">Page {i}</a>"#
        ));
    }
    body.push_str("</nav>");
    for i in 0..50 {
        body.push_str(&format!(
            r#"<form id="form-{i}" action="/submit/{i}" method="POST">
                <input name="field_a_{i}" value="val_a" />
                <input name="field_b_{i}" value="val_b" />
                <textarea name="notes_{i}">Notes for form {i}</textarea>
                <select name="priority_{i}">
                    <option value="low">Low</option>
                    <option value="med">Medium</option>
                    <option value="high">High</option>
                </select>
                <button>Submit {i}</button>
            </form>"#
        ));
    }
    body.push_str("</body></html>");

    let html = pagesnob::parse(&body);

    assert_eq!(html.links.len(), 200);
    assert_eq!(html.forms.len(), 50);
    assert_eq!(html.selects.len(), 50);
    assert!(html.has_text("Big Page"));
    assert!(html.has_link("Page 0"));
    assert!(html.has_link("Page 199"));
    assert_eq!(html.input_value("notes_25"), Some("Notes for form 25"));
}

#[test]
fn parse_large_document_repeated() {
    // Parse the same large-ish document many times to stress-test allocations
    let mut body = String::from("<html><body>");
    for i in 0..100 {
        body.push_str(&format!(
            r#"<div><a href="/item/{i}">Item {i}</a>
            <form id="f{i}" action="/do/{i}" method="POST">
                <input name="x_{i}" value="{i}" />
                <button>Go {i}</button>
            </form></div>"#
        ));
    }
    body.push_str("</body></html>");

    for _ in 0..500 {
        let html = pagesnob::parse(&body);
        assert_eq!(html.links.len(), 100);
        assert_eq!(html.forms.len(), 100);
    }
}
