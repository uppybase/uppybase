use laravel::model::{HasMany, model};
use laravel::str::Uuid;
use laravel::time::Timestamp;

use crate::models::{Announcement, AnnouncementLevel};

/// What was written once for several status pages. Every page has an announcement of its own, which is all that visitors,
/// feeds and emails know of; this only remembers that they belong together.
#[model]
pub struct SharedAnnouncement {
    pub id: Uuid,
    pub title: String,
    pub body: Option<String>,
    #[default]
    pub level: AnnouncementLevel,
    /// How many pages it was posted on. Some may have deleted theirs since.
    pub pages: i32,
    /// Those it was resolved on together have the same moment, which tells them from pages that were earlier.
    pub resolved_at: Option<Timestamp>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,

    #[has_many]
    pub announcements: HasMany<Announcement>,
}
