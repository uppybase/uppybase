use laravel::mail as mailer;

use crate::automations::events::Payload;
use crate::mail::{self, AlertingFailed};
use crate::models::{RecordedEvent, Role, User};

/// Emails every admin that a monitor went down without anyone being alerted. A failure to send it
/// is only logged: it must not undo or retry the work that found the problem.
pub async fn nobody_alerted(event: &RecordedEvent, reason: &str) {
    let monitor = Payload::of(event)
        .monitor
        .map_or_else(|| "A monitor".to_owned(), |monitor| monitor.name);

    if let Err(error) = email_admins(monitor, reason).await {
        tracing::warn!(%error, "the admins could not be emailed about a monitor nobody was alerted of");
    }
}

async fn email_admins(monitor: String, reason: &str) -> laravel::Result<()> {
    let sender = mail::sender().await?;
    let admins = User::query().filter(User::role.eq(Role::Admin)).get().await?;

    for admin in &admins {
        mailer::to(admin)
            .queue(AlertingFailed {
                sender: sender.clone(),
                monitor: monitor.clone(),
                reason: reason.to_owned(),
            })
            .await?;
    }

    Ok(())
}
