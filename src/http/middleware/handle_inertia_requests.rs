use laravel::inertia::{self, Props, props};
use laravel::prelude::*;
use serde_json::json;

use crate::models::{Installation, User};

pub struct HandleInertiaRequests;

impl inertia::Middleware for HandleInertiaRequests {
    async fn share(&self, request: &Request) -> laravel::Result<Props> {
        let user: Option<User> = match request.session() {
            Ok(_) => request.user().await?,
            Err(_) => None,
        };

        // Only people who are signed in are told, so a status page never says what the server behind it does.
        let installation = match user {
            Some(_) => Some(Installation::current().await?),
            None => None,
        };

        Ok(props! {
            installation => installation.map(|installation| json!({ "role": installation.role, "moved_to": installation.moved_to })),
            name => laravel::config().app.name.clone(),
            version => env!("CARGO_PKG_VERSION"),
            auth => json!({
                "user": user.map(|user| json!({ "id": user.id, "name": user.name, "email": user.email, "role": user.role, "timezone": user.timezone, "clock": user.clock, "start_page": user.start_page })),
            }),
            status => request.session().ok().and_then(|session| session.get::<String>("status")),
        })
    }

    fn configure(&self, config: inertia::Config) -> inertia::Config {
        config.encrypt_history(true)
    }

    fn error_page(&self) -> Option<&str> {
        Some("Error")
    }
}
