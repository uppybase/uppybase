use laravel::prelude::*;
use laravel::task;
use laravel::validation::invalid;
use serde_json::json;

use crate::actions::takeover::{self, Failure, Kind, Link, Progress};
use crate::http::handlers::setup_moves::is_running;

#[laravel::input]
#[validate(authenticated)]
pub struct Takeover {
    /// Where the other server reaches this one. Left out, it is `APP_URL`.
    #[validate(max_length(2048))]
    address: Option<String>,
    /// Take over although the other server cannot reach this one, so it passes nothing on.
    #[serde(default)]
    without_passing_on: bool,
}

/// Lets this server take the work over from the one it copies.
pub async fn store(Valid(form): Valid<Takeover>) -> laravel::Result<Response> {
    let Some(link) = Link::current().await? else {
        laravel::abort!(404);
    };
    if is_running().await? {
        laravel::abort!(409);
    }

    let address = match form
        .address
        .as_deref()
        .map(str::trim)
        .filter(|address| !address.is_empty())
    {
        Some(address) => address.to_owned(),
        None => laravel::config().app.url.clone(),
    };
    let address = if form.without_passing_on {
        None
    } else {
        match takeover::ensure_reached_at(&link, &address).await {
            Ok(address) => Some(address),
            Err(error) if error.downcast_ref::<Failure>().is_some() => invalid!(address => error.to_string()),
            Err(error) => return Err(error),
        }
    };

    let progress = Progress::begin(Kind::Takeover).await?;

    // Not a queued job: the last copy replaces the table the queue lives in.
    task::background(async move { takeover::take_over(&link, address, progress).await })?;

    Ok(Json(json!({ "started": true })).into_response())
}
