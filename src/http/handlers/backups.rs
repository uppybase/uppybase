use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use serde_json::{Value, json};

use crate::actions::backups::{self as backup_actions, Refused};
use crate::http::toast;
use crate::models::{Backup, BackupSettings, User};

const LISTED: u64 = 50;

pub async fn index(Authenticated(user): Authenticated<User>) -> laravel::Result<Page> {
    let settings = form_values(&BackupSettings::current().await?);
    let backups = latest(LISTED).await?;

    Ok(inertia::render(
        "settings/Backups",
        props! {
            settings,
            backups,
            confirms_with_code => user.has_two_factor(),
        },
    ))
}

pub async fn store() -> laravel::Result<Redirect> {
    match backup_actions::start().await {
        Ok(_) => toast::success("backup_started", "")?,
        Err(error) if error.is::<Refused>() => toast::error("backup_refused", "", error)?,
        Err(error) => return Err(error),
    }

    Ok(redirect!(index))
}

pub async fn latest(limit: u64) -> laravel::Result<Vec<Backup>> {
    Backup::query()
        .order_by(Backup::created_at.desc())
        .order_by(Backup::id.desc())
        .limit(limit)
        .get()
        .await
}

// The secret access key never goes back to the browser; the form only learns whether one is stored...
pub fn form_values(settings: &BackupSettings) -> Value {
    let s3 = settings.s3.as_deref();

    json!({
        "frequency": settings.frequency,
        "run_at": settings.run_at,
        "weekday": settings.weekday,
        "timezone": settings.timezone,
        "keep": settings.keep,
        "local_enabled": settings.local_enabled,
        "s3_enabled": s3.is_some(),
        "s3_bucket": s3.map(|s3| &s3.bucket),
        "s3_region": s3.map(|s3| &s3.region),
        "s3_endpoint": s3.and_then(|s3| s3.endpoint.as_ref()),
        "s3_access_key_id": s3.map(|s3| &s3.access_key_id),
        "s3_path_style": s3.is_some_and(|s3| s3.path_style),
        "s3_has_secret": s3.is_some(),
    })
}
