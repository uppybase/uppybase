use laravel::prelude::*;

use crate::actions::announcements as announcement_actions;
use crate::actions::logs::{self, Event};
use crate::http::handlers::announcements::{AnnouncementForm, ensure_on_page};
use crate::models::{Announcement, StatusPage};

pub async fn index(status_page: StatusPage) -> laravel::Result<Json<Vec<Announcement>>> {
    let announcements = status_page
        .announcements()
        .order_by(Announcement::created_at.desc())
        .order_by(Announcement::id.desc())
        .get()
        .await?;

    Ok(Json(announcements))
}

pub async fn store(
    status_page: StatusPage,
    Valid(form): Valid<AnnouncementForm>,
) -> laravel::Result<(StatusCode, Json<Announcement>)> {
    let announcement = announcement_actions::create(&status_page, form.settings()).await?;
    logs::record(Event::AnnouncementCreated).on(&announcement).await?;

    Ok((StatusCode::CREATED, Json(announcement)))
}

pub async fn show(status_page: StatusPage, announcement: Announcement) -> laravel::Result<Json<Announcement>> {
    ensure_on_page(&status_page, &announcement)?;

    Ok(Json(announcement))
}

pub async fn update(
    status_page: StatusPage,
    announcement: Announcement,
    Valid(form): Valid<AnnouncementForm>,
) -> laravel::Result<Json<Announcement>> {
    ensure_on_page(&status_page, &announcement)?;
    let announcement = announcement_actions::update(&status_page, announcement, form.settings()).await?;
    logs::record(Event::AnnouncementUpdated).on(&announcement).await?;

    Ok(Json(announcement))
}

pub async fn destroy(status_page: StatusPage, announcement: Announcement) -> laravel::Result<StatusCode> {
    ensure_on_page(&status_page, &announcement)?;
    let entry = logs::record(Event::AnnouncementDeleted).on(&announcement);
    announcement_actions::delete(&status_page, announcement).await?;
    entry.await?;

    Ok(StatusCode::NO_CONTENT)
}
