use laravel::inertia::{self, Page, props};
use laravel::prelude::*;

use crate::actions::backups as backup_actions;
use crate::http::handlers::backup_settings::BackupSettingsForm;
use crate::http::handlers::{backups, dashboard};
use crate::models::BackupSettings;

/// The last, optional step of setup; the same form stays available under Settings.
pub async fn edit() -> laravel::Result<Page> {
    let settings = backups::form_values(&BackupSettings::current().await?);

    Ok(inertia::render("setup/Backups", props! { settings }))
}

pub async fn update(Valid(form): Valid<BackupSettingsForm>) -> laravel::Result<Redirect> {
    backup_actions::configure(form.settings()?).await?;

    Ok(redirect!(dashboard::show))
}
