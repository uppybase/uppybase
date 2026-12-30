use laravel::prelude::*;
use laravel::str::Uuid;
use serde_json::{Value, json};

use crate::actions::coverage::Choices;
use crate::http::handlers::maintenance_windows::selection;

/// What a window would cover, described as it is for the window itself.
#[laravel::input]
#[validate(authenticated)]
pub struct PreviewForm {
    #[serde(default)]
    pub all_monitors: bool,
    #[serde(default)]
    monitor_ids: Vec<Uuid>,
    #[serde(default)]
    monitor_keys: Vec<String>,
    #[validate(allowed_keys("tags", "groups", "environments", "services"))]
    selector: Option<Choices>,
}

/// How many monitors a window would cover now. Nothing is saved.
pub async fn store(Valid(form): Valid<PreviewForm>) -> laravel::Result<Json<Value>> {
    let selection = selection(
        form.all_monitors,
        form.monitor_ids,
        &form.monitor_keys,
        form.selector.as_ref(),
    )
    .await?;

    Ok(Json(json!({ "monitor_count": selection.count().await? })))
}
