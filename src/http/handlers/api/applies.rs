use laravel::auth::Auth;
use laravel::prelude::*;

use crate::actions::configuration::{self, Answer};
use crate::models::ApiKey;

/// Makes the installation as the document says. The document is read as it was sent: elsewhere blank text turns into
/// nothing, and here the two differ.
pub async fn store(auth: Auth<ApiKey>, request: Request) -> laravel::Result<Json<Answer>> {
    let sent = request.content().cloned().unwrap_or_default();

    let key = auth.user().await?.map(|key| key.id);

    Ok(Json(configuration::apply(&sent, key).await?))
}
