use axum::handler::Handler;
use axum::{Extension, Router};

use crate::permissions::Verb;

use crate::spawn_blocking::{self, SpawnBlocking};

pub struct Resources<S = ()> {
    path: String,
    member_path: String,
    router: Router<S>,
}

fn plural<S: Clone + Send + Sync + 'static>(path: &str) -> Resources<S> {
    Resources {
        path: path.to_string(),
        member_path: format!("{path}/{{id}}"),
        router: Router::new(),
    }
}

fn singular<S: Clone + Send + Sync + 'static>(path: &str) -> Resources<S> {
    Resources {
        path: path.to_string(),
        member_path: path.to_string(),
        router: Router::new(),
    }
}

// Each action's route carries its verb, which `Auth::permit` checks against.
impl<S: Clone + Send + Sync + 'static> Resources<S> {
    pub fn index<F, T>(mut self, handler: F) -> Self
    where
        SpawnBlocking<F>: Handler<T, S>,
        T: 'static,
    {
        self.router = self.router.route(
            &self.path,
            spawn_blocking::get(handler).layer(Extension(Verb::Index)),
        );
        self
    }

    pub fn create<F, T>(mut self, handler: F) -> Self
    where
        SpawnBlocking<F>: Handler<T, S>,
        T: 'static,
    {
        self.router = self.router.route(
            &self.path,
            spawn_blocking::post(handler).layer(Extension(Verb::Create)),
        );
        self
    }

    pub fn new<F, T>(mut self, handler: F) -> Self
    where
        SpawnBlocking<F>: Handler<T, S>,
        T: 'static,
    {
        self.router = self.router.route(
            &format!("{}/new", self.path),
            spawn_blocking::get(handler).layer(Extension(Verb::New)),
        );
        self
    }

    pub fn show<F, T>(mut self, handler: F) -> Self
    where
        SpawnBlocking<F>: Handler<T, S>,
        T: 'static,
    {
        self.router = self.router.route(
            &self.member_path,
            spawn_blocking::get(handler).layer(Extension(Verb::Show)),
        );
        self
    }

    pub fn edit<F, T>(mut self, handler: F) -> Self
    where
        SpawnBlocking<F>: Handler<T, S>,
        T: 'static,
    {
        self.router = self.router.route(
            &format!("{}/edit", self.member_path),
            spawn_blocking::get(handler).layer(Extension(Verb::Edit)),
        );
        self
    }

    pub fn update<F, T>(mut self, handler: F) -> Self
    where
        SpawnBlocking<F>: Handler<T, S>,
        T: 'static,
    {
        self.router = self.router.route(
            &self.member_path,
            spawn_blocking::put(handler).layer(Extension(Verb::Update)),
        );
        self
    }

    pub fn destroy<F, T>(mut self, handler: F) -> Self
    where
        SpawnBlocking<F>: Handler<T, S>,
        T: 'static,
    {
        self.router = self.router.route(
            &self.member_path,
            spawn_blocking::delete(handler).layer(Extension(Verb::Destroy)),
        );
        self
    }
}

pub trait ResourceExt<S: Clone + Send + Sync + 'static> {
    fn resources(self, path: &str, f: impl FnOnce(Resources<S>) -> Resources<S>) -> Self;
    fn resource(self, path: &str, f: impl FnOnce(Resources<S>) -> Resources<S>) -> Self;
}

impl<S: Clone + Send + Sync + 'static> ResourceExt<S> for Router<S> {
    fn resources(self, path: &str, f: impl FnOnce(Resources<S>) -> Resources<S>) -> Self {
        self.merge(f(plural(path)).router)
    }

    fn resource(self, path: &str, f: impl FnOnce(Resources<S>) -> Resources<S>) -> Self {
        self.merge(f(singular(path)).router)
    }
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::{Method, Request};
    use axum::{Extension, Router};
    use tower::ServiceExt;

    use super::ResourceExt;
    use crate::permissions::Verb;

    fn verb(Extension(verb): Extension<Verb>) -> String {
        format!("{verb:?}")
    }

    async fn verb_of(router: &Router, method: Method, uri: &str) -> String {
        let request = Request::builder()
            .method(method)
            .uri(uri)
            .body(Body::empty())
            .unwrap();
        let response = router.clone().oneshot(request).await.unwrap();
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        String::from_utf8(bytes.to_vec()).unwrap()
    }

    #[tokio::test]
    async fn every_action_carries_its_verb() {
        let router = Router::new()
            .resources("/items", |r| {
                r.index(verb)
                    .create(verb)
                    .new(verb)
                    .show(verb)
                    .edit(verb)
                    .update(verb)
                    .destroy(verb)
            })
            .resource("/profile", |r| r.show(verb).edit(verb));
        assert_eq!(verb_of(&router, Method::GET, "/items").await, "Index");
        assert_eq!(verb_of(&router, Method::POST, "/items").await, "Create");
        assert_eq!(verb_of(&router, Method::GET, "/items/new").await, "New");
        assert_eq!(verb_of(&router, Method::GET, "/items/1").await, "Show");
        assert_eq!(verb_of(&router, Method::GET, "/items/1/edit").await, "Edit");
        assert_eq!(verb_of(&router, Method::PUT, "/items/1").await, "Update");
        assert_eq!(
            verb_of(&router, Method::DELETE, "/items/1").await,
            "Destroy"
        );
        assert_eq!(verb_of(&router, Method::GET, "/profile").await, "Show");
        assert_eq!(verb_of(&router, Method::GET, "/profile/edit").await, "Edit");
    }
}
