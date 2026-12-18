use laravel::auth::RequestGuard;
use laravel::container::singleton;
use laravel::model::update;
use laravel::prelude::*;

use crate::models::ApiKey;

/// Authenticates API requests by the `Authorization: Bearer` token of an API key, as that key.
#[singleton]
pub struct ApiKeys;

impl RequestGuard for ApiKeys {
    type User = ApiKey;

    async fn user(&self, request: &mut Request) -> laravel::Result<Option<ApiKey>> {
        let Some(token) = request.bearer_token() else {
            return Ok(None);
        };

        let Some(mut key) = ApiKey::first_where(ApiKey::token_hash.eq(ApiKey::hash(token))).await? else {
            return Ok(None);
        };

        if key.is_expired() {
            return Ok(None);
        }

        // Recording every request would turn each read into a write, so usage is tracked to the minute...
        let now = laravel::now();
        let is_stale = key
            .last_used_at
            .is_none_or(|used| used < now.minus(1.minute()).timestamp());

        if is_stale {
            update!(key { last_used_at: now }).await?;
        }

        Ok(Some(key))
    }
}
