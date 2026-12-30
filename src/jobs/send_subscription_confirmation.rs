use laravel::mail;
use laravel::queue::{Queueable, job};
use laravel::str::{Uuid, uuid7};

use crate::actions::{installation, mail_log, page_subscribers};
use crate::mail::{ConfirmSubscription, page_sender};
use crate::models::{PageSubscriber, StatusPage};

/// Asks an address whether its reader really wants the news of a page. It runs for every sign-up and finds out here
/// whether there is anything to send.
#[derive(Queueable)]
pub struct SendSubscriptionConfirmation {
    pub subscriber_id: Uuid,
    /// Shared by all attempts at the email. Jobs queued before it existed have none.
    #[serde(default = "uuid7")]
    pub reference: Uuid,
}

#[job(queue = "subscribers", tries = 3, backoff = [1.minutes(), 5.minutes()], timeout = 30.seconds())]
impl SendSubscriptionConfirmation {
    async fn handle(self) -> laravel::Result<()> {
        if !installation::is_active().await? {
            return Ok(());
        }

        let Some(subscriber) = PageSubscriber::find(self.subscriber_id).await? else {
            return Ok(());
        };
        let page = StatusPage::find_or_fail(subscriber.status_page_id).await?;

        if !page_subscribers::are_welcome(&page).await? || !page_subscribers::claim_confirmation(subscriber.id).await? {
            return Ok(());
        }

        let sent = mail::to(subscriber.email.as_str())
            .send(ConfirmSubscription {
                sender: page_sender(&page).await?,
                reference: self.reference,
                page: page.name.clone(),
                page_url: page.address(),
                url: page.subscription_url(&subscriber.token),
            })
            .await;

        if let Err(error) = sent {
            page_subscribers::release_confirmation(subscriber.id).await?;

            return Err(error);
        }

        Ok(())
    }

    async fn failed(self, error: &laravel::Error) -> laravel::Result<()> {
        mail_log::give_up(self.reference, &error.to_string()).await
    }
}
