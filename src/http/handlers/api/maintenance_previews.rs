use laravel::prelude::*;
use serde_json::Value;

use crate::actions::maintenance::Author;
use crate::http::handlers::api::maintenance_windows::ensure_allowed;
use crate::http::handlers::maintenance_previews::{self, PreviewForm};
use crate::models::ApiKey;

/// How many monitors a window would cover now, for a script that wants to be sure before it starts.
pub async fn store(
    Authenticated(key): Authenticated<ApiKey>,
    Valid(form): Valid<PreviewForm>,
) -> laravel::Result<Json<Value>> {
    ensure_allowed(Author::of(&key), !form.all_monitors)?;

    maintenance_previews::store(Valid(form)).await
}
