use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use serde_json::Value;

use crate::actions::monitor_transfer;
use crate::http::toast;
use crate::models::Monitor;

/// The monitors of an export file, each still as it was written: one broken entry must not sink the rest.
#[laravel::input]
#[validate(authenticated)]
pub struct ImportFile {
    #[validate(required, max_items(500))]
    pub monitors: Vec<Value>,
}

pub async fn create() -> laravel::Result<Page> {
    Ok(inertia::render(
        "settings/Import",
        props! { monitorCount => Monitor::query().count().await? },
    ))
}

pub async fn store(Valid(file): Valid<ImportFile>) -> laravel::Result<Redirect> {
    let imported = monitor_transfer::import(file.monitors).await?;

    toast::success("monitors_imported", &imported.to_string())?;

    Ok(Redirect::back())
}
