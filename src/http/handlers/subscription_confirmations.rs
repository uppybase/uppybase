use laravel::prelude::*;
use serde_json::{Value, json};

use crate::actions::page_subscribers;
use crate::http::handlers::public_page_subscribers::ensure_active;
use crate::models::StatusPage;

pub async fn store(
    status_page: StatusPage,
    Params((_, token)): Params<(String, String)>,
) -> laravel::Result<Json<Value>> {
    ensure_active().await?;
    if !page_subscribers::are_welcome(&status_page).await? {
        return Err(laravel::abort(404));
    }
    let Some(subscriber) = page_subscribers::holding(&status_page, &token).await? else {
        return Err(laravel::abort(404));
    };

    page_subscribers::confirm(subscriber).await?;

    Ok(Json(json!({ "ok": true })))
}
