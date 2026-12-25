use laravel::cache;
use laravel::model::{create, update};

use crate::actions::page_mails;
use crate::models::{Announcement, AnnouncementLevel, StatusPage};

/// Everything a person or API client chooses about an announcement. A `None` keeps what it already has.
pub struct AnnouncementSettings {
    pub title: String,
    pub body: Option<String>,
    pub level: Option<AnnouncementLevel>,
    pub resolved: Option<bool>,
    /// Whether the page's subscribers get it by email too.
    pub notify_subscribers: bool,
}

pub async fn create(page: &StatusPage, settings: AnnouncementSettings) -> laravel::Result<Announcement> {
    let resolved_at = settings.resolved.unwrap_or(false).then(laravel::now);

    let announcement = create!(Announcement {
        status_page_id: page.id,
        title: settings.title,
        body: settings.body,
        level: settings.level.unwrap_or(AnnouncementLevel::Info),
        resolved_at,
    })
    .await?;

    cache::forget(&page.cache_key()).await?;
    if settings.notify_subscribers {
        page_mails::announce(page, &announcement).await?;
    }

    Ok(announcement)
}

pub async fn update(
    page: &StatusPage,
    mut announcement: Announcement,
    settings: AnnouncementSettings,
) -> laravel::Result<Announcement> {
    // Resolving again keeps the moment it was first resolved...
    let resolved_at = match settings.resolved {
        Some(true) => announcement.resolved_at.or_else(|| Some(laravel::now().timestamp())),
        Some(false) => None,
        None => announcement.resolved_at,
    };
    let level = settings.level.unwrap_or(announcement.level);

    update!(announcement {
        title: settings.title,
        body: settings.body,
        level,
        resolved_at,
    })
    .await?;

    cache::forget(&page.cache_key()).await?;
    if settings.notify_subscribers {
        page_mails::announce(page, &announcement).await?;
    }

    Ok(announcement)
}

pub async fn delete(page: &StatusPage, announcement: Announcement) -> laravel::Result<()> {
    announcement.delete().await?;
    cache::forget(&page.cache_key()).await?;

    Ok(())
}
