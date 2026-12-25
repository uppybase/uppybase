use laravel::mail;
use laravel::queue::{Queueable, job};
use laravel::str::Uuid;

use crate::actions::{installation, page_subscribers};
use crate::mail::{ConfirmSubscription, page_sender};
use crate::models::{PageSubscriber, StatusPage};

/// Asks an address whether its reader really wants the news of a page. It runs for every sign-up and finds out here
/// whether there is anything to send.
#[derive(Queueable)]
pub struct SendSubscriptionConfirmation {
    pub subscriber_id: Uuid,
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
}
