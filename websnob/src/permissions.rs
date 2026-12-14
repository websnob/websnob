use std::cell::Cell;

use axum::response::Response;

use crate::error::WebsnobError;

thread_local! {
    static PERMISSIONS_CHECKED: Cell<bool> = const { Cell::new(false) };
}

pub fn mark_checked() {
    PERMISSIONS_CHECKED.with(|c| c.set(true));
}

/// Takes the thread-local flag value and resets it. Returns true if permissions were checked.
fn take_checked() -> bool {
    PERMISSIONS_CHECKED.with(|c| {
        let val = c.get();
        c.set(false);
        val
    })
}

/// Forgets a check left on this thread by an earlier handler, e.g. one that panicked after it.
pub(crate) fn reset_checked() {
    PERMISSIONS_CHECKED.with(|c| c.set(false));
}

/// Marker type inserted into response extensions to indicate permissions were checked.
#[derive(Clone)]
pub struct PermissionsChecked;

/// Call this after a handler returns (on the same blocking thread) to transfer the
/// permissions-checked flag into the response extensions so the async middleware can verify it.
pub fn transfer_permissions_checked(mut response: Response) -> Response {
    if take_checked() {
        response.extensions_mut().insert(PermissionsChecked);
    }
    response
}

pub struct Permissions {
    permissions: Vec<&'static str>,
}

impl Permissions {
    pub fn new() -> Self {
        Self {
            permissions: Vec::new(),
        }
    }

    pub fn allow(mut self, permission: &'static str, condition: bool) -> Self {
        if condition {
            self.permissions.push(permission);
        }
        self
    }

    pub fn can(&self, action: &str) -> bool {
        self.permissions.contains(&action)
    }

    pub fn check(&self, action: &str) -> Result<(), WebsnobError> {
        if !self.permissions.contains(&action) {
            return Err(WebsnobError::Forbidden(
                "You do not have permission to perform this action.".into(),
            ));
        }
        Ok(())
    }

    pub fn checked(&self) {
        mark_checked();
    }
}
