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

/// What a request does to a record: the action of the resource route it came through.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verb {
    Index,
    Show,
    New,
    Create,
    Edit,
    Update,
    Destroy,
}

/// What a `permit_model!` rule lists; New's form goes with Create, and Edit's with Update, so neither is listed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Allow {
    Index,
    Show,
    Create,
    Update,
    Destroy,
    /// Every verb.
    All,
    /// Index and Show.
    Read,
    /// Create, Update and Destroy, and so New and Edit.
    Write,
}

impl Allow {
    /// Whether a rule listing `self` allows `verb`.
    pub fn covers(self, verb: Verb) -> bool {
        match self {
            Allow::Index => verb == Verb::Index,
            Allow::Show => verb == Verb::Show,
            Allow::Create => matches!(verb, Verb::New | Verb::Create),
            Allow::Update => matches!(verb, Verb::Edit | Verb::Update),
            Allow::Destroy => verb == Verb::Destroy,
            Allow::All => true,
            Allow::Read => matches!(verb, Verb::Index | Verb::Show),
            Allow::Write => !matches!(verb, Verb::Index | Verb::Show),
        }
    }
}

/// Whether something in `allowed` covers `verb`.
pub fn allows_verb(allowed: impl IntoIterator<Item = Allow>, verb: Verb) -> bool {
    allowed.into_iter().any(|allowed| allowed.covers(verb))
}

/// A model `Authable::permit_verb` can check; `permit_model!` implements it for every model it lists.
pub trait Permittable<A> {
    /// Whether `auth` may do `verb` to this model; asking doesn't count as the request's permission check.
    fn allows(&self, verb: Verb, auth: &A) -> bool;

    /// Fails unless `auth` may do `verb` to this model, counting as the request's permission check: a 404 for a record `auth` may not even see, so its existence doesn't leak, otherwise a 403.
    fn permit(&self, verb: Verb, auth: &A) -> Result<(), WebsnobError> {
        mark_checked();
        if self.allows(verb, auth) {
            return Ok(());
        }
        let member = matches!(verb, Verb::Show | Verb::Edit | Verb::Update | Verb::Destroy);
        if member && !self.allows(Verb::Show, auth) {
            return Err(WebsnobError::NotFound);
        }
        Err(WebsnobError::Forbidden(
            "You do not have permission to perform this action.".into(),
        ))
    }
}

/// Implements `Permittable` for every listed model, from one match-like block: each arm binds the model and gives what `auth` may do to it, as anything that iterates `Allow`s (an array, a `Vec`, an `Option`).
#[macro_export]
macro_rules! permit_model {
    (($auth:ident: &$user:ty) { $($model:ident($pat:pat) => $verbs:expr),+ $(,)? }) => {
        $(
            impl $crate::permissions::Permittable<$user> for $model {
                #[allow(unused_variables)]
                fn allows(&self, verb: $crate::permissions::Verb, $auth: &$user) -> bool {
                    let $pat = self;
                    $crate::permissions::allows_verb($verbs, verb)
                }
            }
        )+
    };
}

#[cfg(test)]
mod tests {
    use super::{Allow, Permittable, Verb, allows_verb, reset_checked, take_checked};
    use crate::error::WebsnobError;

    struct Doc;
    struct Reader;

    impl Permittable<Reader> for Doc {
        fn allows(&self, verb: Verb, _auth: &Reader) -> bool {
            allows_verb([Allow::Show], verb)
        }
    }

    struct Secret;

    impl Permittable<Reader> for Secret {
        fn allows(&self, _verb: Verb, _auth: &Reader) -> bool {
            false
        }
    }

    #[test]
    fn a_record_you_cannot_see_is_not_found() {
        assert!(matches!(
            Secret.permit(Verb::Edit, &Reader),
            Err(WebsnobError::NotFound)
        ));
        assert!(matches!(
            Secret.permit(Verb::Index, &Reader),
            Err(WebsnobError::Forbidden(_))
        ));
        assert!(matches!(
            Doc.permit(Verb::Destroy, &Reader),
            Err(WebsnobError::Forbidden(_))
        ));
    }

    #[test]
    fn asking_is_no_check_but_permitting_is() {
        reset_checked();
        assert!(Doc.allows(Verb::Show, &Reader));
        assert!(!take_checked());
        assert!(Doc.permit(Verb::Destroy, &Reader).is_err());
        assert!(take_checked());
    }

    #[test]
    fn allows_verb_allows_only_listed_verbs() {
        assert!(allows_verb([Allow::Show, Allow::Update], Verb::Update));
        assert!(!allows_verb([Allow::Show], Verb::Destroy));
        assert!(!allows_verb([], Verb::Show));
    }

    #[test]
    fn allows_verb_expands_shorthands() {
        assert!(allows_verb([Allow::All], Verb::Destroy));
        for verb in [Verb::Index, Verb::Show] {
            assert!(allows_verb([Allow::Read], verb));
            assert!(!allows_verb([Allow::Write], verb));
        }
        for verb in [
            Verb::New,
            Verb::Create,
            Verb::Edit,
            Verb::Update,
            Verb::Destroy,
        ] {
            assert!(allows_verb([Allow::Write], verb));
            assert!(!allows_verb([Allow::Read], verb));
        }
    }

    #[test]
    fn new_and_edit_go_with_create_and_update() {
        assert!(allows_verb([Allow::Create], Verb::New));
        assert!(allows_verb([Allow::Update], Verb::Edit));
        assert!(!allows_verb([Allow::Show], Verb::Edit));
        assert!(!allows_verb([Allow::Index], Verb::New));
    }
}
