use laravel::prelude::*;
use laravel::task;
use laravel::validation::invalid;
use serde_json::json;

use crate::actions::takeover::{self, Failure, Kind, Progress};
use crate::models::User;

#[laravel::input]
#[validate(anyone)]
pub struct Pairing {
    #[validate(required, max_length(2048))]
    address: String,
    #[validate(required, max_length(255))]
    code: String,
}

/// Starts a fresh installation as a copy of another server, in place of creating its first admin.
///
/// Like the rest of setup this is open to whoever gets here first, and only while the installation
/// has no users. Without a pairing code that the other server made, nothing is copied.
pub async fn store(Valid(form): Valid<Pairing>) -> laravel::Result<Response> {
    if User::query().exists().await? || is_running().await? {
        laravel::abort!(409);
    }

    // This server was installed with a key of its own, so it keeps it and has the secrets sent apart.
    let link = match takeover::connect(&form.address, &form.code, true).await {
        Ok((link, _)) => link,
        Err(error) => match error.downcast_ref::<Failure>() {
            Some(Failure::NotACode | Failure::Refused | Failure::Tampered) => invalid!(code => error.to_string()),
            Some(_) => invalid!(address => error.to_string()),
            None => return Err(error),
        },
    };

    let progress = Progress::begin(Kind::Copy).await?;

    // Not a queued job: the copy replaces the table the queue lives in.
    task::background(async move { takeover::copy(&link, progress).await })?;

    Ok(Json(json!({ "started": true })).into_response())
}

pub async fn is_running() -> laravel::Result<bool> {
    Ok(Progress::current().await?.is_some_and(|progress| progress.is_running()))
}
