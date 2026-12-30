use laravel::prelude::*;
use serde_json::{Value, json};

use crate::actions::{mail_log, page_subscribers};
use crate::http::handlers::public_page_subscribers::ensure_active;
use crate::models::StatusPage;

/// Always possible, also when the page went private or stopped taking subscribers. Doing it twice is fine: a mail
/// program may send its one-click request again.
pub async fn store(
    status_page: StatusPage,
    Params((_, token)): Params<(String, String)>,
) -> laravel::Result<Json<Value>> {
    ensure_active().await?;
    if let Some(subscriber) = page_subscribers::holding(&status_page, &token).await? {
        subscriber.delete().await?;
        mail_log::forget_former_subscribers().await?;
    }

    Ok(Json(json!({ "ok": true })))
}
