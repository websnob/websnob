use std::backtrace::Backtrace;
use std::marker::PhantomData;

use axum::http::StatusCode;
use axum::response::IntoResponse;
use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct FieldError {
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
}

/// (constraint_name, error_message, field)
pub type ConstraintMapping = (&'static str, &'static str, Option<&'static str>);

/// An app's database constraints, mapped to the messages `AppError` answers with when one is broken.
pub trait ConstraintList {
    const CONSTRAINTS: &'static [ConstraintMapping];
}

/// A handler's error: a `WebsnobError`, with `?` on a Diesel error mapping the app's constraints `C`.
pub struct AppError<C> {
    pub error: WebsnobError,
    constraints: PhantomData<fn() -> C>,
}

impl<C> std::fmt::Debug for AppError<C> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.error.fmt(f)
    }
}

impl<C> From<WebsnobError> for AppError<C> {
    fn from(error: WebsnobError) -> Self {
        AppError {
            error,
            constraints: PhantomData,
        }
    }
}

impl<C: ConstraintList> From<diesel::result::Error> for AppError<C> {
    fn from(error: diesel::result::Error) -> Self {
        WebsnobError::from_diesel(error, C::CONSTRAINTS).into()
    }
}

impl<C> IntoResponse for AppError<C> {
    fn into_response(self) -> axum::response::Response {
        self.error.into_response()
    }
}

#[derive(Debug)]
pub enum WebsnobError {
    NotFound,
    Unauthorized,
    Forbidden(String),
    /// The request clashes with what already exists, e.g. a record with the same unique id.
    Conflict(String),
    Validation(Vec<FieldError>),
    Internal {
        msg: String,
        hint: Option<String>,
        backtrace: Backtrace,
    },
    Constraint {
        message: String,
        field: Option<String>,
    },
}

#[derive(Serialize)]
struct ErrorBody {
    errors: Vec<FieldError>,
}

/// A `garde` validation report as a 422, one field error per failed rule: what `JsonOrForm` returns
/// for a request body, and what a service validating a value it built itself returns too.
impl From<garde::Report> for WebsnobError {
    fn from(report: garde::Report) -> Self {
        let errors = report
            .iter()
            .map(|(path, error)| FieldError {
                message: error.message().to_string(),
                field: if path.is_empty() {
                    None
                } else {
                    Some(path.to_string())
                },
            })
            .collect();
        WebsnobError::Validation(errors)
    }
}

impl WebsnobError {
    pub fn one(message: impl Into<String>) -> Self {
        WebsnobError::Validation(vec![FieldError {
            message: message.into(),
            field: None,
        }])
    }

    pub fn one_with_field(message: impl Into<String>, field: impl Into<String>) -> Self {
        WebsnobError::Validation(vec![FieldError {
            message: message.into(),
            field: Some(field.into()),
        }])
    }

    /// The human-readable messages of this error, as they appear in its response body.
    pub fn messages(&self) -> Vec<String> {
        match self {
            WebsnobError::NotFound => vec!["Not found".into()],
            WebsnobError::Unauthorized => vec!["Unauthorized".into()],
            WebsnobError::Forbidden(message) | WebsnobError::Conflict(message) => {
                vec![message.clone()]
            }
            WebsnobError::Validation(errors) => errors.iter().map(|e| e.message.clone()).collect(),
            WebsnobError::Internal { msg, .. } => vec![format!("Internal error: {msg}")],
            WebsnobError::Constraint { message, .. } => vec![message.clone()],
        }
    }

    pub fn from_diesel(error: diesel::result::Error, constraints: &[ConstraintMapping]) -> Self {
        if let diesel::result::Error::DatabaseError(kind, ref info) = error {
            if matches!(kind, diesel::result::DatabaseErrorKind::Unknown)
                && info.message() == "cached plan must not change result type"
            {
                return WebsnobError::Internal {
                    msg: info.message().to_string(),
                    hint: Some(
                        "The database schema changed while the server was running. Restart the server to fix this."
                            .into(),
                    ),
                    backtrace: Backtrace::force_capture(),
                };
            }

            if let Some(name) = info.constraint_name() {
                for &(constraint, message, field) in constraints {
                    if name == constraint {
                        return WebsnobError::Constraint {
                            message: message.to_string(),
                            field: field.map(|f| f.to_string()),
                        };
                    }
                }
            }
        }
        match error {
            diesel::result::Error::NotFound => WebsnobError::NotFound,
            other => WebsnobError::Internal {
                msg: other.to_string(),
                hint: None,
                backtrace: Backtrace::force_capture(),
            },
        }
    }
}

/// A 500's body: full details while developing, none in release, where they would leak SQL, constraint names and paths.
fn internal_error_body(
    msg: &str,
    hint: Option<String>,
    backtrace: &Backtrace,
    detailed: bool,
) -> serde_json::Value {
    if !detailed {
        return serde_json::json!({ "errors": [{ "message": "Internal error" }] });
    }
    let backtrace = format!("{backtrace:?}")
        .lines()
        .map(|line| line.trim().to_string())
        .filter(|line| !line.is_empty())
        .collect::<String>();
    serde_json::json!({
        "errors": [{ "message": format!("Internal error: {msg}"), "hint": hint, "backtrace": backtrace }]
    })
}

impl IntoResponse for WebsnobError {
    fn into_response(self) -> axum::response::Response {
        match self {
            WebsnobError::NotFound => StatusCode::NOT_FOUND.into_response(),
            WebsnobError::Unauthorized => StatusCode::UNAUTHORIZED.into_response(),
            WebsnobError::Forbidden(message) => (
                StatusCode::FORBIDDEN,
                axum::Json(ErrorBody {
                    errors: vec![FieldError {
                        message,
                        field: None,
                    }],
                }),
            )
                .into_response(),
            WebsnobError::Conflict(message) => (
                StatusCode::CONFLICT,
                axum::Json(ErrorBody {
                    errors: vec![FieldError {
                        message,
                        field: None,
                    }],
                }),
            )
                .into_response(),
            WebsnobError::Validation(errors) => (
                StatusCode::UNPROCESSABLE_ENTITY,
                axum::Json(ErrorBody { errors }),
            )
                .into_response(),
            WebsnobError::Internal {
                msg,
                hint,
                backtrace,
            } => {
                // The tracing layer reports this to monitoring; nothing else should, or it shows
                // up twice. The backtrace is a field, not part of the message, which is what
                // issues are grouped by.
                tracing::error!(hint = ?hint, backtrace = %backtrace, "Internal error: {msg}");

                let body = internal_error_body(&msg, hint, &backtrace, cfg!(debug_assertions));
                (StatusCode::INTERNAL_SERVER_ERROR, axum::Json(body)).into_response()
            }
            WebsnobError::Constraint { message, field } => {
                let errors = vec![FieldError { message, field }];
                (
                    StatusCode::UNPROCESSABLE_ENTITY,
                    axum::Json(ErrorBody { errors }),
                )
                    .into_response()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::backtrace::Backtrace;

    use super::internal_error_body;

    #[test]
    fn test_a_release_500_hides_the_details() {
        let body = internal_error_body(
            "relation \"users\" does not exist",
            Some("hint".into()),
            &Backtrace::force_capture(),
            false,
        );
        assert_eq!(
            body,
            serde_json::json!({ "errors": [{ "message": "Internal error" }] })
        );
    }

    #[test]
    fn test_a_development_500_shows_the_details() {
        let body = internal_error_body(
            "boom",
            Some("Restart the server".into()),
            &Backtrace::force_capture(),
            true,
        );
        let error = &body["errors"][0];
        assert_eq!(error["message"], "Internal error: boom");
        assert_eq!(error["hint"], "Restart the server");
        assert!(!error["backtrace"].as_str().unwrap().is_empty());
    }
}
