use axum::Router;
use axum::handler::Handler;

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

impl<S: Clone + Send + Sync + 'static> Resources<S> {
    pub fn index<F, T>(mut self, handler: F) -> Self
    where
        SpawnBlocking<F>: Handler<T, S>,
        T: 'static,
    {
        self.router = self.router.route(&self.path, spawn_blocking::get(handler));
        self
    }

    pub fn create<F, T>(mut self, handler: F) -> Self
    where
        SpawnBlocking<F>: Handler<T, S>,
        T: 'static,
    {
        self.router = self.router.route(&self.path, spawn_blocking::post(handler));
        self
    }

    pub fn new<F, T>(mut self, handler: F) -> Self
    where
        SpawnBlocking<F>: Handler<T, S>,
        T: 'static,
    {
        self.router = self
            .router
            .route(&format!("{}/new", self.path), spawn_blocking::get(handler));
        self
    }

    pub fn show<F, T>(mut self, handler: F) -> Self
    where
        SpawnBlocking<F>: Handler<T, S>,
        T: 'static,
    {
        self.router = self
            .router
            .route(&self.member_path, spawn_blocking::get(handler));
        self
    }

    pub fn edit<F, T>(mut self, handler: F) -> Self
    where
        SpawnBlocking<F>: Handler<T, S>,
        T: 'static,
    {
        self.router = self.router.route(
            &format!("{}/edit", self.member_path),
            spawn_blocking::get(handler),
        );
        self
    }

    pub fn update<F, T>(mut self, handler: F) -> Self
    where
        SpawnBlocking<F>: Handler<T, S>,
        T: 'static,
    {
        self.router = self
            .router
            .route(&self.member_path, spawn_blocking::put(handler));
        self
    }

    pub fn destroy<F, T>(mut self, handler: F) -> Self
    where
        SpawnBlocking<F>: Handler<T, S>,
        T: 'static,
    {
        self.router = self
            .router
            .route(&self.member_path, spawn_blocking::delete(handler));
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
