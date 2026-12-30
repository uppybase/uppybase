use laravel::model::{BelongsTo, Faker, IntoCreate, create, factory, model};
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

use crate::models::{SharedAnnouncement, StatusPage};

/// Something the team tells visitors of a status page in its own words, shown at the top until it is resolved.
#[model]
pub struct Announcement {
    pub id: Uuid,
    pub status_page_id: Uuid,
    /// Set when it was posted on several pages at once. It stays inside: nobody outside may learn that another page got
    /// the same.
    #[serde(skip)]
    pub shared_announcement_id: Option<Uuid>,
    pub title: String,
    pub body: Option<String>,
    #[default]
    pub level: AnnouncementLevel,
    pub resolved_at: Option<Timestamp>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,

    #[belongs_to]
    pub status_page: BelongsTo<StatusPage>,
}

impl Announcement {
    /// Whether this page still says what was written for all of them.
    pub fn says_the_same_as(&self, shared: &SharedAnnouncement) -> bool {
        (&self.title, &self.body, self.level) == (&shared.title, &shared.body, shared.level)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum AnnouncementLevel {
    Info,
    Warning,
    Critical,
}

#[factory(Announcement)]
pub struct AnnouncementFactory;

impl AnnouncementFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<Announcement> {
        create!(Announcement {
            status_page: StatusPage::factory(),
            title: fake.name(),
        })
    }

    pub fn resolved(self) -> Self {
        self.state(|announcement, _| announcement.resolved_at(laravel::now()))
    }
}
