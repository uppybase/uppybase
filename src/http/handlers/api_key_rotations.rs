use laravel::inertia;
use laravel::model::update;
use laravel::prelude::*;

use crate::actions::logs::{self, Event};
use crate::http::handlers::api_keys;
use crate::models::{ApiKey, KeyLifetime, User};

#[laravel::input]
#[validate(authenticated)]
pub struct KeyRotation {
    lifetime: KeyLifetime,
}

/// Swaps a key's token for a new one, keeping its name and access, so whatever uses it only needs the new secret.
pub async fn store(
    Authenticated(user): Authenticated<User>,
    mut api_key: ApiKey,
    Valid(form): Valid<KeyRotation>,
) -> laravel::Result<Redirect> {
    let may_rotate = match api_key.user_id {
        Some(owner_id) => owner_id == user.id,
        None => user.is_admin(),
    };

    if !may_rotate {
        return Err(laravel::abort(404));
    }

    let token = ApiKey::generate_token();

    update!(api_key {
        token_hash: ApiKey::hash(&token),
        token_prefix: ApiKey::prefix(&token),
        expires_at: form.lifetime.expires_at(),
        expiry_reminded_at: None,
        last_used_at: None,
    })
    .await?;
    logs::record(Event::ApiKeyRotated).on(&api_key).await?;

    // The token exists only in this one response; afterwards only its hash is known...
    inertia::flash("apiKey", serde_json::json!({ "name": api_key.name, "token": token }))?;

    Ok(redirect!(api_keys::index))
}
