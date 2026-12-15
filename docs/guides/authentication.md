---
layout: guide
title: Authentication
description: Sign users in with revocable database sessions and bearer tokens.
---

<div class="intro" markdown="1">
After reading this guide, you will know:

* How Websnob sessions work, and why they live in the database.
* How to sign users in and out.
* How to require a signed-in user for a group of routes.
* How API clients authenticate with bearer tokens.
* How tests sign in without a login request.
</div>

* TOC
{:toc}

## Sessions in the Database

When a user signs in, Websnob creates a row in the `sessions` table with a random 64-character token, and puts the token in a cookie. On every request, it looks the token up.

That costs a query per request, but every session can be taken back. Delete the row, and the session ends on the next request: when a user signs out, when they change their password, or when an administrator removes them. A self-contained token, like a JWT, can't be revoked before it expires.

```sql
CREATE TABLE sessions (
  id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  authable_type TEXT NOT NULL,
  authable_id BIGINT NOT NULL,
  token TEXT NOT NULL UNIQUE,
  created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
```

`authable_type` says what kind of account the session belongs to, so one table serves users, administrators and any other kind of account.

## Who Can Sign In

A model that can sign in implements `Authable`: it names its type, and says how to find itself from a token:

```rust
use websnob::auth::Authable;

impl Authable for User {
    const AUTHABLE_TYPE: &'static str = "User";

    fn authable_id(&self) -> i64 {
        self.id
    }

    fn authenticate(token: &str, conn: &mut PgConnection) -> Result<Self, WebsnobError> {
        let expires_after = websnob::clock::now() - chrono::Duration::hours(24);
        sessions::table
            .inner_join(users::table.on(users::id.eq(sessions::authable_id)))
            .filter(sessions::token.eq(token))
            .filter(sessions::authable_type.eq(Self::AUTHABLE_TYPE))
            .filter(sessions::created_at.gt(expires_after))
            .select(User::as_select())
            .first(conn)
            .map_err(|_| WebsnobError::Unauthorized)
    }
}
```

Because `authenticate` is your code, so are the rules: here a session expires 24 hours after it was created.

## Signing In and Out

Signing in is creating a session, and signing out is destroying it, so both are actions of a singular resource:

```rust
.resource("/session", |r| r.new(session::new).create(session::create).destroy(session::destroy))
```

`create` checks the password and creates the session:

```rust
pub fn create(jar: CookieJar, mut conn: DbConn, JsonOrForm(creds): JsonOrForm<Credentials>) -> Result<Response, AppError> {
    let user: Option<User> = users::table
        .filter(users::username.eq(&creds.username))
        .first(&mut *conn)
        .optional()?;

    let hash = user.as_ref().map(|user| user.password_hash.as_str());
    let (Some(user), true) = (&user, websnob::bcrypt::verify_user(&creds.password, hash)) else {
        return Err(WebsnobError::one("Invalid credentials").into());
    };

    let jar = jar.create_session::<User>(&mut conn, user.id)?.flash_success("Welcome back!");
    Ok(redirect(jar, safe_return_to(creds.return_to.as_deref()).unwrap_or("/books")))
}
```

Answer a wrong username and a wrong password with the same message, so the form doesn't reveal which usernames exist. Take the same time over both, too: `verify_user` does a password check's work even when there's no such user, because an answer that comes back faster for unknown usernames reveals them as surely as a different message would.

Use `optional()` rather than turning every error into "Invalid credentials": a missing row means no such user, but any other database error is a real failure, and should be a 500 that's reported, not a sign-in that mysteriously never works.

`return_to` is the page a signed-out visitor was sent here from; see [Requiring a Signed-In User](#requiring-a-signed-in-user). `safe_return_to`, from `websnob::middlewares::authenticate_session`, passes only a path on your own site, so a link can't use your sign-in page to send someone elsewhere.

`destroy` deletes the session row and the cookie:

```rust
pub fn destroy(jar: CookieJar, mut conn: DbConn) -> Result<Response, AppError> {
    let jar = jar.destroy_session(&mut conn)?.flash_success("You have been signed out.");
    Ok(redirect(jar, "/"))
}
```

If the row can't be deleted, the request fails rather than telling the user they're logged out while their token still works.

`create_session` and `destroy_session` come from Websnob's `SessionExt` trait, in `websnob::auth`. The session cookie is `HttpOnly`, so scripts can't read it, and `SameSite=Lax`. In release builds, Websnob's middleware also marks every cookie `Secure`, so browsers only send it over HTTPS.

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

An account type with a sign-in page of its own, like administrators who sign in at `/admin-session/new`, names it in its `Authable` impl, and `authenticate_session::<Admin>` sends signed-out visitors there:

```rust
impl Authable for Admin {
    const AUTHABLE_TYPE: &'static str = "Admin";
    const SIGN_IN_PATH: &'static str = "/admin-session/new";
    // ...
}
```

The sign-in form sends `return_to` back in a hidden field, so the user lands where they meant to go. Anything else, like a form submission or a request with `Accept: application/json`, gets a 401. A new app's `session` handlers already do all of this.

A handler gets the signed-in user with the `Auth` extractor:

```rust
pub fn index(auth: Auth<User>, templates: Templates, mut conn: DbConn) -> Result<impl IntoResponse, AppError> {
    let books = books::table.filter(books::owner_id.eq(auth.id)).load::<Book>(&mut *conn)?;
    ...
}
```

To let a route work both signed in and signed out, use `identify_session` instead of `authenticate_session`: it identifies the user when there is one, and lets the request through when there isn't.

## API Clients

API clients send their token in a header instead of a cookie:

```
Authorization: Bearer 3f2a9c…
```

Use the `authenticate_bearer` layer for their routes. It finds the account with the same `authenticate` function:

```rust
let api = Router::new()
    .resources("/books", |r| r.create(api::books::create))
    .layer(middleware::from_fn_with_state(state.clone(), authenticate_bearer::<ApiClient>));

Router::new().nest("/api", api)
```

## Testing

Tests don't sign in through the login form. Before the first test, Websnob's test setup creates a user and a session for each database connection, and `app.login("user")` puts that session's cookie on the test's requests. Signing in costs nothing, so every test can start signed in. Test the login form itself once, with its own test:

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
