use laravel::auth::Auth;
use laravel::prelude::*;

use crate::actions::configuration::{self, Answer};
use crate::models::ApiKey;

/// Tells what applying the document would do, and does nothing.
pub async fn store(auth: Auth<ApiKey>, request: Request) -> laravel::Result<Json<Answer>> {
    let can_write = match auth.user().await? {
        Some(key) => key.can_write().await?,
        None => false,
    };
    let sent = request.content().cloned().unwrap_or_default();

    Ok(Json(configuration::preview(&sent, can_write).await?))
}
