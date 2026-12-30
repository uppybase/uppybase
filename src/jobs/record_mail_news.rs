use laravel::prelude::*;
use laravel::queue::{Attempt, Queueable, job};

use crate::actions::mail_webhooks;
use crate::support::mail_webhooks::{MailNews, Named};

/// Notes in the mail log what a provider said about an email.
#[derive(Queueable)]
pub struct RecordMailNews {
    pub news: MailNews,
}

#[job(tries = 4, backoff = [5.seconds(), 30.seconds(), 2.minutes()], timeout = 30.seconds())]
impl RecordMailNews {
    async fn handle(self, attempt: &Attempt) -> laravel::Result<()> {
        if let Some(message) = mail_webhooks::message_of(&self.news).await? {
            return mail_webhooks::record(&message, &self.news).await;
        }

        // News can overtake the answer that holds the provider's id. An email nobody here knows was sent by another
        // app on the same account.
        if matches!(self.news.message, Named::Theirs(_)) {
            match attempt.number() {
                1 => attempt.release(5.seconds()),
                2 => attempt.release(30.seconds()),
                3 => attempt.release(2.minutes()),
                _ => {}
            }
        }

        Ok(())
    }
}
