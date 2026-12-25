use laravel::prelude::*;

use crate::actions::announcements::{self as announcement_actions, AnnouncementSettings};
use crate::actions::logs::{self, Event};
use crate::http::toast;
use crate::models::{Announcement, AnnouncementLevel, StatusPage};

#[laravel::input]
#[validate(authenticated)]
pub struct AnnouncementForm {
    #[validate(required, max_length(255))]
    title: String,
    #[validate(max_length(5000))]
    body: Option<String>,
    level: Option<AnnouncementLevel>,
    resolved: Option<bool>,
    #[serde(default)]
    notify_subscribers: bool,
}

pub async fn store(status_page: StatusPage, Valid(form): Valid<AnnouncementForm>) -> laravel::Result<Redirect> {
    let announcement = announcement_actions::create(&status_page, form.settings()).await?;

    logs::record(Event::AnnouncementCreated).on(&announcement).await?;
    toast::success("announcement_created", &announcement.title)?;

    Ok(Redirect::back())
}

pub async fn update(
    status_page: StatusPage,
    announcement: Announcement,
    Valid(form): Valid<AnnouncementForm>,
) -> laravel::Result<Redirect> {
    ensure_on_page(&status_page, &announcement)?;
    let announcement = announcement_actions::update(&status_page, announcement, form.settings()).await?;

    logs::record(Event::AnnouncementUpdated).on(&announcement).await?;
    toast::success("announcement_updated", &announcement.title)?;

    Ok(Redirect::back())
}

pub async fn destroy(status_page: StatusPage, announcement: Announcement) -> laravel::Result<Redirect> {
    ensure_on_page(&status_page, &announcement)?;
    let entry = logs::record(Event::AnnouncementDeleted).on(&announcement);
    toast::success("announcement_deleted", &announcement.title)?;
    announcement_actions::delete(&status_page, announcement).await?;
    entry.await?;

    Ok(Redirect::back())
}

impl AnnouncementForm {
    pub fn settings(self) -> AnnouncementSettings {
        AnnouncementSettings {
            title: self.title,
            body: self.body,
            level: self.level,
            resolved: self.resolved,
            notify_subscribers: self.notify_subscribers,
        }
    }
}

/// An announcement reached through another page's address does not exist as far as the caller can tell.
pub fn ensure_on_page(page: &StatusPage, announcement: &Announcement) -> laravel::Result<()> {
    if announcement.status_page_id != page.id {
        return Err(laravel::abort(404));
    }

    Ok(())
}
