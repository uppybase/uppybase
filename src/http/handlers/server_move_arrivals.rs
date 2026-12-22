use laravel::prelude::*;
use serde_json::json;

use crate::actions::relay;
use crate::actions::takeover::Link;

/// Looks at every name the installation is reached on and says which server answers there now.
pub async fn store() -> laravel::Result<Response> {
    let Some(link) = Link::arrived().await? else {
        laravel::abort!(404);
    };

    Ok(Json(json!({ "names": relay::arrivals(&link).await? })).into_response())
}
