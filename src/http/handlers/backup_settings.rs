use laravel::prelude::*;
use laravel::validation::invalid;

use crate::actions::backups::{self as backup_actions, Bucket, Settings};
use crate::http::handlers::backups;
use crate::http::toast;
use crate::models::{BackupFrequency, DayOfWeek};

#[laravel::input]
#[validate(authenticated)]
pub struct BackupSettingsForm {
    frequency: BackupFrequency,
    #[validate(required, regex(r"\A([01]\d|2[0-3]):[0-5]\d\z").message("Enter the time as HH:MM."), label = "time")]
    run_at: String,
    weekday: DayOfWeek,
    #[validate(required, timezone, label = "time zone")]
    timezone: String,
    #[validate(required, between(1, 365), label = "number of backups to keep")]
    keep: i32,
    local_enabled: bool,

    s3_enabled: bool,
    #[validate(max_length(255), label = "bucket")]
    s3_bucket: Option<String>,
    #[validate(max_length(64), label = "region")]
    s3_region: Option<String>,
    #[validate(url, max_length(2048), label = "endpoint")]
    s3_endpoint: Option<String>,
    #[validate(max_length(255), label = "access key ID")]
    s3_access_key_id: Option<String>,
    #[validate(max_length(255), label = "secret access key")]
    s3_secret_access_key: Option<String>,
    s3_path_style: Option<bool>,
}

pub async fn update(Valid(form): Valid<BackupSettingsForm>) -> laravel::Result<Redirect> {
    backup_actions::configure(form.settings()?).await?;

    toast::success("backup_settings_updated", "")?;

    Ok(redirect!(backups::index))
}

impl BackupSettingsForm {
    pub fn settings(self) -> laravel::Result<Settings> {
        let s3 = if self.s3_enabled {
            let Some(bucket) = self.s3_bucket else {
                invalid!(s3_bucket => "The bucket field is required.");
            };
            let Some(access_key_id) = self.s3_access_key_id else {
                invalid!(s3_access_key_id => "The access key ID field is required.");
            };

            Some(Bucket {
                bucket,
                region: self.s3_region.unwrap_or_else(|| "us-east-1".into()),
                endpoint: self.s3_endpoint,
                access_key_id,
                secret_access_key: self.s3_secret_access_key,
                path_style: self.s3_path_style.unwrap_or(false),
            })
        } else {
            None
        };

        Ok(Settings {
            frequency: self.frequency,
            run_at: self.run_at,
            weekday: self.weekday,
            timezone: self.timezone,
            keep: self.keep,
            local_enabled: self.local_enabled,
            s3,
        })
    }
}
