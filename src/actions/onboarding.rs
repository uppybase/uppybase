use serde::Serialize;

use crate::models::{BackupFrequency, BackupSettings, MailSettings, Monitor, NotificationChannel, User};

/// Which of the first things to do with a new installation are done.
#[derive(Serialize)]
pub struct Progress {
    monitor: bool,
    channel: bool,
    mail: bool,
    backups: bool,
}

/// The getting-started list for `user`, until it is finished or they put it away.
pub async fn progress(user: &User) -> laravel::Result<Option<Progress>> {
    if !user.is_admin() || user.onboarding_dismissed_at.is_some() {
        return Ok(None);
    }

    let progress = Progress {
        monitor: Monitor::query().exists().await?,
        channel: NotificationChannel::query().exists().await?,
        // The `log` mailer only writes emails to the log, so it does not count as mail that arrives.
        mail: MailSettings::current().await?.is_some() || laravel::config().mail.default != "log",
        backups: BackupSettings::query()
            .first()
            .await?
            .is_some_and(|settings| settings.frequency != BackupFrequency::Off),
    };
    let is_finished = progress.monitor && progress.channel && progress.mail && progress.backups;

    Ok((!is_finished).then_some(progress))
}
