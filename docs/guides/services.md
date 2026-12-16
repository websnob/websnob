---
layout: guide
title: Services
description: Move work out of handlers into plain functions you can call from anywhere and test on their own.
---

<div class="intro" markdown="1">
After reading this guide, you will know:

* When code belongs in a service rather than a handler or a model.
* What a service function looks like.
* How a page, an API and a job share one service.
* How to test a service.
</div>

* TOC
{:toc}

## When to Write a Service

A handler reads the request, calls what does the work, and answers. Most handlers are a query and a template, or a form and an insert, and need nothing more. Move code into a service when:

* it's longer than a short helper,
* more than one handler needs it, like a page and an API that both create a book,
* a [scheduled job]({{ '/guides/scheduled-jobs.html' | relative_url }}) or a binary needs it too,
* it's a calculation worth testing without HTTP.

Models stay thin: structs, and small methods like `create`. Work that touches several tables, or has rules of its own, is a service. See [Models and Diesel]({{ '/guides/models.html' | relative_url }}).

## A Service Is a Function

Services live in `blog/src/services/`, one file per piece of work, named for what it does: `create_loan.rs`, `calculate_fines.rs`. A service is a plain function. It takes a connection and what it needs, and returns a result:

```rust
use diesel::prelude::*;
use websnob::error::WebsnobError;

use crate::app_error::AppError;
use crate::models::{Book, Loan, Member, NewLoan};
use crate::schema::loans;

/// Lends a book to a member, unless they already have too many.
pub fn create_loan(conn: &mut PgConnection, member: &Member, book: &Book) -> Result<Loan, AppError> {
    let open: i64 = loans::table
        .filter(loans::member_id.eq(member.id).and(loans::returned_at.is_null()))
        .count()
        .get_result(conn)?;
    if open >= member.max_loans() {
        return Err(WebsnobError::one("You have too many books on loan").into());
    }
    Ok(NewLoan { member_id: member.id, book_id: book.id, borrowed_at: websnob::clock::now() }.create(conn)?)
}
```

* **It takes `&mut PgConnection`, not `DbConn`.** Then a handler, a job, a seed and a test can all call it, each with the connection it has.
* **It returns `AppError`.** A `WebsnobError` answers the request with the right status, like a 422 or a 409, and a database error that breaks a constraint becomes a 422 with your message. The handler just uses `?`.
* **It doesn't know about HTTP.** No extractors, no templates, no redirects. Those are the handler's job.
* **It takes its values, not the form.** When a service needs the user's input, give it a struct of its own, so callers that don't have a form, like a CSV import, can build one.

Re-export services from `services/mod.rs`, so handlers write `services::create_loan`.

## One Service, Several Callers

When the same thing can happen from a page and from an API, both handlers call the service, and differ only in how they answer:

```rust
// handlers/loans.rs
pub fn create(jar: CookieJar, auth: Auth<Member>, mut conn: DbConn, JsonOrForm(form): JsonOrForm<LoanForm>) -> Result<Response, AppError> {
    let book = books::table.find(form.book_id).first::<Book>(&mut *conn)?;
    auth.permit(&book)?;
    services::create_loan(&mut conn, &auth, &book)?;
    Ok(redirect_with_flash(jar, "/loans", "Enjoy the book."))
}

// handlers/api/loans.rs
pub fn create(auth: Auth<Member>, mut conn: DbConn, JsonOrForm(input): JsonOrForm<LoanInput>) -> Result<impl IntoResponse, AppError> {
    let book = books::table.find(input.book_id).first::<Book>(&mut *conn)?;
    auth.permit(&book)?;
    let loan = services::create_loan(&mut conn, &auth, &book)?;
    Ok(Json(json!({ "id": loan.id })))
}
```

The rules then can't drift apart: a loan made through the API is checked exactly like one made on the page. Each handler still checks its permission itself, as every handler does; `&mut conn` and `&auth` pass a `DbConn` and an `Auth<Member>` where the service asks for a `&mut PgConnection` and a `&Member`.

A service that receives input from callers without `JsonOrForm`, like a CSV import, validates the input itself, with the same `garde` rules:

```rust
garde::Validate::validate(&input).map_err(WebsnobError::from)?;
```

## Transactions

A service that writes more than once runs in a transaction, so a failure halfway leaves nothing behind:

```rust
pub fn return_book(conn: &mut PgConnection, loan: &Loan) -> Result<(), AppError> {
    conn.transaction(|conn| {
        diesel::update(loans::table.find(loan.id)).set(loans::returned_at.eq(websnob::clock::now())).execute(conn)?;
        services::calculate_fine(conn, loan)?;
        Ok(())
    })
}
```

A transaction inside another one becomes a savepoint, so a service can call another service that opens its own.

## Calculations

Code that only computes, like a fine from a number of days, takes values and returns values, without a connection:

```rust
pub fn fine_for(days_late: i64) -> Money {
    Money::from_cents(days_late.clamp(0, 30) * 50)
}
```

It's the easiest code to test, and the fastest to run. When a service mixes queries and arithmetic, split out the arithmetic.

## Testing Services

Most services are covered by the tests of the handlers that call them: a test that borrows a book through the page tests `create_loan` too. Test through the routes first. See [Testing Websnob Applications]({{ '/guides/testing.html' | relative_url }}).

Add tests next to the service for what's awkward to reach through a page: edge cases of a calculation, or many combinations of input. A calculation needs only `#[test]`:

```rust
#[test]
fn test_fine_is_capped_at_30_days() {
    assert_eq!(fine_for(45), fine_for(30));
}
```

A service that queries uses `TestApp` for its connection, without making a request:

```rust
#[tokio::test]
async fn test_too_many_loans() {
    let mut app = TestApp::new().await;
    let member = NewMember { max_loans: 0, ..Default::default() }.create(&mut app.conn()).unwrap();
    let book = NewBook::default().create(&mut app.conn()).unwrap();

    let result = create_loan(&mut app.conn(), &member, &book);

    assert!(result.is_err());
}
```

Its changes are rolled back at the end of the test, like a request's.
