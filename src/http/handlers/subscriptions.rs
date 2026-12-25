use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use serde_json::json;

use crate::actions::page_subscribers;
use crate::models::StatusPage;

/// What keeps a page about one subscriber between them and this app.
pub const PRIVATE: [(&str, &str); 3] = [
    ("cache-control", "no-store"),
    // The address holds the token, so no other site gets to see it.
    ("referrer-policy", "no-referrer"),
    ("x-robots-tag", "noindex"),
];

/// Only shows the buttons. Mail scanners open every link in an email, so opening one must not change a thing.
pub async fn show(status_page: StatusPage, Params((_, token)): Params<(String, String)>) -> laravel::Result<Page> {
    let subscriber = page_subscribers::holding(&status_page, &token).await?;
    // Whoever opens an address that never belonged to anyone learns nothing about a page that is not public.
    if subscriber.is_none() && !status_page.published {
        return Err(laravel::abort(404));
    }

    let state = match &subscriber {
        Some(subscriber) if subscriber.confirmed_at.is_some() => "confirmed",
        Some(_) => "unconfirmed",
        None => "unknown",
    };

    let page = inertia::render(
        "status/Subscription",
        props! {
            page => json!({ "name": status_page.name, "theme": status_page.theme }),
            state,
            email => subscriber.map(|subscriber| subscriber.email),
        },
    );

    Ok(page.with_headers(PRIVATE))
}
