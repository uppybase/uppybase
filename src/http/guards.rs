use laravel::auth::RequestGuard;
use laravel::container::singleton;
use laravel::model::update;
use laravel::prelude::*;
use laravel::rate_limit::{self, Limit};

use crate::models::ApiKey;

/// How often one address may come without a valid key before it is told to slow down.
const REFUSALS: Limit = Limit::per_minute(60);

/// Authenticates API requests by the `Authorization: Bearer` token of an API key, as that key.
#[singleton]
pub struct ApiKeys;

impl RequestGuard for ApiKeys {
    type User = ApiKey;

    async fn user(&self, request: &mut Request) -> laravel::Result<Option<ApiKey>> {
        let key = match request.bearer_token() {
            Some(token) => ApiKey::first_where(ApiKey::token_hash.eq(ApiKey::hash(token))).await?,
            None => None,
        };

        // Only refusals count, and a valid key never looks at the count: behind a proxy that is not
        // trusted, or in one office, a broken script shares its address with scripts that work...
        let Some(mut key) = key.filter(|key| !key.is_expired()) else {
            rate_limit::attempt(&format!("api-refusals:{}", request.ip_network()), REFUSALS).await??;

            return Ok(None);
        };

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
