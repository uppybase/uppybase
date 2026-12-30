use laravel::queue::{Queueable, job};
use laravel::str::Uuid;

use crate::actions::{installation, mail_log, page_mails};
use crate::models::PageMailStatus;

/// Sends one mailing to one subscriber.
#[derive(Queueable)]
pub struct SendPageMail {
    pub delivery_id: Uuid,
}

#[job(queue = "subscribers", tries = 3, backoff = [1.minutes(), 5.minutes()], timeout = 30.seconds())]
impl SendPageMail {
    async fn handle(self) -> laravel::Result<()> {
        // It stays queued on its record: the server that takes over has the same record, and queues it again.
        if !installation::is_active().await? {
            return Ok(());
        }

        page_mails::deliver(self.delivery_id).await
    }

    async fn failed(self, error: &laravel::Error) -> laravel::Result<()> {
        mail_log::give_up(self.delivery_id, &error.to_string()).await?;
        page_mails::mark(self.delivery_id, PageMailStatus::Failed).await
    }
}
