use laravel::inertia::{self, Props, props};
use laravel::prelude::*;
use serde_json::json;

use crate::actions::installation;
use crate::actions::takeover::Link;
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

        // Where a server that stands by got its copy, so its banner can say where to take over.
        let copies_from = match &installation {
            Some(_) => Link::current().await?.map(|link| link.from),
            None => None,
        };

        let role = match &installation {
            Some(_) => Some(installation::role().await?),
            None => None,
        };

        Ok(props! {
            installation => installation.map(|installation| json!({ "role": role, "moved_to": installation.moved_to, "copies_from": copies_from })),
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
