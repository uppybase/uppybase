use laravel::model::{BelongsTo, Faker, IntoCreate, create, factory, model};
use laravel::str::Uuid;
use laravel::time::Timestamp;

use crate::models::StatusPage;

/// Someone who gets the news of a status page by email. Unsubscribing deletes the row.
#[model]
pub struct PageSubscriber {
    pub id: Uuid,
    pub status_page_id: Uuid,
    pub email: String,
    /// Proves that a visitor is the one who reads this address: only emails to it carry the token.
    #[serde(skip)]
    pub token: String,
    /// Empty until they pressed the button in the first email. Nothing else is sent before that.
    pub confirmed_at: Option<Timestamp>,
    pub confirmation_sent_at: Option<Timestamp>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,

    #[belongs_to]
    pub status_page: BelongsTo<StatusPage>,
}

impl PageSubscriber {
    pub fn new_token() -> String {
        laravel::str::random(48)
    }
}

#[factory(PageSubscriber)]
pub struct PageSubscriberFactory;

impl PageSubscriberFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<PageSubscriber> {
        create!(PageSubscriber {
            status_page: StatusPage::factory(),
            email: format!("{}-{}", laravel::str::random(8), fake.email()).to_lowercase(),
            token: PageSubscriber::new_token(),
            confirmed_at: laravel::now(),
        })
    }

    pub fn unconfirmed(self) -> Self {
        self.state(|subscriber, _| subscriber.confirmed_at(None::<Timestamp>))
    }
}
