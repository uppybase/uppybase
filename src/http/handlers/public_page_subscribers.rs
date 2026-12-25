use laravel::prelude::*;
use serde_json::{Value, json};

use crate::actions::{installation, page_subscribers};
use crate::models::StatusPage;

#[laravel::input]
#[validate(anyone)]
pub struct SubscriptionForm {
    #[transform(lowercase)]
    #[validate(required, email, max_length(255))]
    email: String,
    /// Not for people: the page hides it, so whoever fills it in is a script.
    website: Option<String>,
}

/// The answer is the same for a new address, a known one and a script, so it tells nobody who subscribed.
pub async fn store(
    status_page: StatusPage,
    Valid(form): Valid<SubscriptionForm>,
) -> laravel::Result<(StatusCode, Json<Value>)> {
    ensure_active().await?;
    if !page_subscribers::are_welcome(&status_page).await? {
        return Err(laravel::abort(404));
    }

    if form.website.is_none_or(|website| website.is_empty()) {
        page_subscribers::subscribe(&status_page, &form.email).await?;
    }

    Ok((StatusCode::ACCEPTED, Json(json!({ "ok": true }))))
}

/// A server that does not do the work would only lose what a visitor changes, as another one holds the real list.
pub async fn ensure_active() -> laravel::Result<()> {
    if !installation::is_active().await? {
        laravel::abort!(503, "This page cannot take changes right now. Try again later.");
    }

    Ok(())
}
