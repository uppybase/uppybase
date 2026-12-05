use laravel::inertia::{self, Page};
use laravel::prelude::*;

use crate::actions::mail_settings as mail_actions;
use crate::http::handlers::mail_settings::{self, MailForm};
use crate::http::handlers::setup_backups;

/// An optional step after creating the admin account; the same form stays available under Settings.
pub async fn edit() -> laravel::Result<Page> {
    Ok(inertia::render("setup/Mail", mail_settings::form_props().await?))
}

pub async fn update(Valid(form): Valid<MailForm>) -> laravel::Result<Redirect> {
    mail_actions::save(form.choices()).await?;

    Ok(redirect!(setup_backups::edit))
}
