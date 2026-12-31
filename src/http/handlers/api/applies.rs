use laravel::prelude::*;

use crate::actions::configuration::{self, Answer};

/// Makes the installation as the document says. The document is read as it was sent: elsewhere blank text turns into
/// nothing, and here the two differ.
pub async fn store(request: Request) -> laravel::Result<Json<Answer>> {
    let sent = request.content().cloned().unwrap_or_default();

    Ok(Json(configuration::apply(&sent).await?))
}
