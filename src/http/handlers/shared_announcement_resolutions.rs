use laravel::prelude::*;

use crate::actions::logs::{self, Event};
use crate::actions::shared_announcements;
use crate::http::toast;
use crate::models::SharedAnnouncement;

pub async fn store(shared_announcement: SharedAnnouncement) -> laravel::Result<Redirect> {
    let outcome = shared_announcements::resolve(&shared_announcement).await?;

    logs::record(Event::SharedAnnouncementResolved)
        .on(&shared_announcement)
        .with("count", outcome.pages)
        .await?;
    toast::success("shared_announcement_resolved", &outcome.pages.to_string())?;

    Ok(Redirect::back())
}

pub async fn destroy(shared_announcement: SharedAnnouncement) -> laravel::Result<Redirect> {
    let outcome = shared_announcements::reopen(&shared_announcement).await?;

    logs::record(Event::SharedAnnouncementReopened)
        .on(&shared_announcement)
        .with("count", outcome.pages)
        .await?;
    toast::success("shared_announcement_reopened", &outcome.pages.to_string())?;

    Ok(Redirect::back())
}
