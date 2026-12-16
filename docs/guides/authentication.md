---
layout: guide
title: Authentication
description: Sign users in with encrypted cookie sessions that can still be revoked, and bearer tokens.
---

<div class="intro" markdown="1">
After reading this guide, you will know:

* How Websnob sessions work: an encrypted cookie, revoked with a `session_epoch`.
* How to sign users in and out.
* How to keep your own values in the session.
* How to require a signed-in user for a group of routes.
* How API clients authenticate with bearer tokens.
* How tests sign in without a login request.
</div>

* TOC
{:toc}

## Sessions in an Encrypted Cookie

The session is a cookie, like Rails' `CookieStore`: it holds who is signed in, and any values your app keeps between requests. It's encrypted and authenticated with AES-256-GCM, under the `SESSION_KEY` setting in `secrets.encrypted`, so users can neither read nor change it. No table stores sessions, and a request that doesn't need the signed-in account makes no query for it.

A cookie the server doesn't store can't be deleted, so revoking works another way. Each account has a `session_epoch`, and the cookie records the epoch the account had when it signed in. Loading the signed-in account checks that the two still match:

```sql
ALTER TABLE users ADD COLUMN session_epoch BIGINT NOT NULL DEFAULT 0;
```

Signing out adds one to the epoch, which ends every session of the account at once: in this browser, in the others, and in any copy of the cookie someone took. Do the same when a user changes their password, or an administrator locks them out. A self-contained token, like a JWT, can't be revoked before it expires.

`SESSION_KEY` is 64 hex digits, different in each environment; `websnob new` makes them, and `openssl rand -hex 32` makes another. Changing it signs everybody out.

## Who Can Sign In

A model that can sign in implements `Authable`, which names its type, and `SessionAuthable`, which names its table and epoch:

```rust
use websnob::auth::{Authable, SessionAuthable};

impl Authable for User {
    const AUTHABLE_TYPE: &'static str = "User";

    fn authable_id(&self) -> i64 {
        self.id
    }
}

impl SessionAuthable for User {
    const TABLE: &'static str = "users";
    const PERSISTENT_COOKIE: bool = true;

    fn session_epoch(&self) -> i64 {
        self.session_epoch
    }
}
```

That's the `User` a new app has, in `blog_models/src/models/user.rs`; the model also derives `QueryableByName`. On a request, Websnob takes the sign-in from the cookie, checks that it is a `User`'s and hasn't expired, and loads the user with that id and that `session_epoch`. A sign-in lasts `SESSION_MAX_AGE_HOURS`, 24 by default; `PERSISTENT_COOKIE` makes the cookie last as long, and without it the cookie ends when the browser closes. A sign-in that matches no account is a 401, but a database that fails is a 500, not a signed-out user.

For other rules, override `find_signed_in`, which does the lookup.

## Signing In and Out

Signing in is creating a session, and signing out is destroying it, so both are actions of a singular resource:

```rust
.resource("/session", |r| r.new(session::new).create(session::create).destroy(session::destroy))
```

`create` checks the password and signs in:

```rust
pub fn create(jar: CookieJar, session: Session, mut conn: DbConn, JsonOrForm(creds): JsonOrForm<Credentials>) -> Result<Response, AppError> {
    let user: Option<User> = users::table
        .filter(users::username.eq(&creds.username))
        .first(&mut *conn)
        .optional()?;

    let hash = user.as_ref().map(|user| user.password_hash.as_str());
    let (Some(user), true) = (&user, websnob::bcrypt::verify_user(&creds.password, hash)) else {
        return Err(WebsnobError::one("Invalid credentials").into());
    };

    session.sign_in(user);
    let jar = jar.flash_success("Welcome back!");
    Ok(redirect(jar, safe_return_to(creds.return_to.as_deref()).unwrap_or("/books")))
}
```

Answer a wrong username and a wrong password with the same message, so the form doesn't reveal which usernames exist. Take the same time over both, too: `verify_user` does a password check's work even when there's no such user, because an answer that comes back faster for unknown usernames reveals them as surely as a different message would.

Use `optional()` rather than turning every error into "Invalid credentials": a missing row means no such user, but any other database error is a real failure, and should be a 500 that's reported, not a sign-in that mysteriously never works.

`return_to` is the page a signed-out visitor was sent here from; see [Requiring a Signed-In User](#requiring-a-signed-in-user). `safe_return_to`, from `websnob::middlewares::authenticate_session`, passes only a path on your own site, so a link can't use your sign-in page to send someone elsewhere.

`destroy` signs out:

```rust
pub fn destroy(jar: CookieJar, session: Session, mut conn: DbConn) -> Result<Response, AppError> {
    session.sign_out::<User>(&mut conn)?;
    Ok(redirect(jar.flash_success("You have been signed out."), "/"))
}
```

`sign_out` moves the user's `session_epoch` on and empties the session. If the epoch can't be updated, the request fails rather than telling the user they're logged out while their cookie still works. To end only this browser's session, as after deleting the account, call `session.clear()`; to end every session without signing out, as after a password change, call `User::end_sessions(conn, user.id)`.

`Session` is in `websnob::session`, and `default_middleware` puts it on every request. It saves the session back to the cookie only when a handler changed it. The cookie is `HttpOnly`, so scripts can't read it, and `SameSite=Lax`. In release builds it's also `Secure`, so browsers only send it over HTTPS.

## Keeping Values in the Session

Anything that serializes to JSON can be kept in the session, until the user signs in or out:

```rust
session.insert("book_filters", &filters);
let filters: Option<BookFilters> = session.get("book_filters");
session.remove("book_filters");
```

`get` gives `None` also when the saved value no longer parses, as after `BookFilters` changed shape, so a deploy doesn't break sessions saved before it. Browsers drop cookies over 4 KB, so keep values small: a selection, not a result. Websnob logs an error when the session grows past that.

## Impersonating

An administrator can act as another account without its password:

```rust
session.impersonate(&user);
```

The administrator's own sign-in is kept in the session, and `session.stop_impersonating()` brings it back; `session.is_impersonating()` tells a template to show a way back. Stopping an impersonation isn't signing the user out, so call it before `sign_out`, which would end the user's own sessions too.

## Passwords

Store a hash, never the password:

```rust
let password_hash = websnob::bcrypt::hash(&password);
let valid = websnob::bcrypt::verify(&attempt, &user.password_hash);
```

When signing in, where the user may not exist, use `verify_user`, which takes an `Option` of the hash; see [Signing In and Out](#signing-in-and-out).

In development and tests, hashing uses a low bcrypt cost, so tests that create users stay fast. Release builds use bcrypt's default cost.

## Requiring a Signed-In User

Put the routes that need a user in their own router, and add the `authenticate_session` layer:

```rust
use websnob::middlewares::authenticate_session;

let authenticated = Router::new()
    .resources("/books", |r| r.index(books::index).show(books::show))
    .layer(middleware::from_fn_with_state(state.clone(), authenticate_session::<User>));
```

A request without a valid session is refused before any handler runs. A page load, a `GET` that doesn't ask for JSON, is redirected to the sign-in page, `/session/new`, with the page in `return_to`:

```
/books?page=2  →  303 See Other, Location: /session/new?return_to=%2Fbooks%3Fpage%3D2
```

An account type with a sign-in page of its own, like administrators who sign in at `/admin-session/new`, names it in its `SessionAuthable` impl, and `authenticate_session::<Admin>` sends signed-out visitors there:

```rust
impl SessionAuthable for Admin {
    const TABLE: &'static str = "admins";
    const SIGN_IN_PATH: &'static str = "/admin-session/new";
    // ...
}
```

The sign-in form sends `return_to` back in a hidden field, so the user lands where they meant to go. Anything else, like a form submission or a request with `Accept: application/json`, gets a 401. A new app's `session` handlers already do all of this.

A handler gets the signed-in user with the `Auth` extractor:

```rust
pub fn index(auth: Auth<User>, templates: Templates, mut conn: DbConn) -> Result<impl IntoResponse, AppError> {
    let books = books::table.filter(books::owner_id.eq(auth.id)).load::<Book>(&mut *conn)?;
    auth.permits(&books)?;
    ...
}
```

`Auth<User>` dereferences to the `User`, so `auth.id` and `auth.username` work, and `auth.permit(&book)` checks a permission for the user. See [Permissions]({{ '/guides/permissions.html' | relative_url }}).

To let a route work both signed in and signed out, use `identify_session` instead of `authenticate_session`: it identifies the user when there is one, and lets the request through when there isn't.

## API Clients

API clients send their token in a header instead of a cookie:

```
Authorization: Bearer 3f2a9c…
```

Use the `authenticate_bearer` layer for their routes. The account type implements `BearerAuthable`, whose `authenticate` finds the account from the token:

```rust
impl BearerAuthable for ApiClient {
    fn authenticate(token: &str, conn: &mut PgConnection) -> Result<Self, WebsnobError> {
        // Look the token's hash up.
    }
}
```

```rust
let api = Router::new()
    .resources("/books", |r| r.create(api::books::create))
    .layer(middleware::from_fn(ensure_permissions_checked))
    .layer(middleware::from_fn_with_state(state.clone(), authenticate_bearer::<ApiClient>));

Router::new().nest("/api", api)
```

## Testing

Tests don't sign in through the login form. Before the first test, Websnob's test setup creates a user for each database connection, and `app.login("user")` puts a session cookie signed in as that user on the test's requests; your `TestConfig`'s `sign_in` says which account each name is. Signing in costs nothing, so every test can start signed in. Test the login form itself once, with its own test:

```rust
#[tokio::test]
async fn test_login() {
    let mut app = TestApp::new().await;
    app.get("/session/new").await
        .fill_input("username", &format!("user-{}", app.index))
        .fill_input("password", "password")
        .click_button("Sign in").await;

    assert!(app.has_text("Welcome back!"));
}
```

Also test that a signed-out visitor is sent to sign in, and that an API client is refused:

```rust
app.get("/books").await;
assert!(app.has_button("Sign in"));

app.set_header("accept", "application/json");
app.get("/books").await;
assert_eq!(app.status(), 401);
```

To test that signing out revokes a stolen cookie, copy the cookie first:

```rust
app.login("user");
let copied = app.cookie("session").unwrap();
app.delete("/session").await;

app.set_cookie("session", &copied);
app.get("/books").await;
assert!(app.has_button("Sign in"));
```

`app.session()` reads what the app saved in the session, like `app.session().get::<BookFilters>("book_filters")`.
