use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use serde::Serialize;

use crate::actions::logs::{self, Event};
use crate::actions::page_services::{self, Placement};
use crate::actions::status_pages as status_page_actions;
use crate::http::handlers::status_pages::StatusPageForm;
use crate::http::handlers::{public_status_pages, status_page_badges};
use crate::models::{PageService, PageTheme, StatusPage};

#[derive(Serialize)]
pub struct StatusPageResource {
    id: Uuid,
    name: String,
    slug: String,
    description: Option<String>,
    published: bool,
    /// Where visitors see the page while it is published.
    url: String,
    custom_domain: Option<String>,
    logo_url: Option<String>,
    theme: PageTheme,
    footer_text: Option<String>,
    subscriptions_enabled: bool,
    outage_mails_enabled: bool,
    /// An SVG image of the page's overall status, for a README or website.
    badge_url: String,
    /// In the order they were placed on the page.
    monitor_ids: Vec<Uuid>,
    /// In the order the page lists them.
    services: Vec<Placement>,
    created_at: Timestamp,
    updated_at: Timestamp,
}

impl StatusPageResource {
    /// Expects the page's monitors and services to be loaded.
    pub fn new(page: StatusPage) -> laravel::Result<Self> {
        let mut monitors: Vec<_> = page.monitors.iter().collect();
        monitors.sort_by(|a, b| (a.join.position, &a.name, a.id).cmp(&(b.join.position, &b.name, b.id)));

        Ok(Self {
            url: route!(public_status_pages::show, &page.slug)?,
            badge_url: route!(status_page_badges::show, &page.slug)?,
            services: page_services::placements(&page),
            monitor_ids: monitors.iter().map(|monitor| monitor.id).collect(),
            id: page.id,
            name: page.name,
            slug: page.slug,
            description: page.description,
            published: page.published,
            custom_domain: page.custom_domain,
            logo_url: page.logo_url,
            theme: page.theme,
            footer_text: page.footer_text,
            subscriptions_enabled: page.subscriptions_enabled,
            outage_mails_enabled: page.outage_mails_enabled,
            created_at: page.created_at,
            updated_at: page.updated_at,
        })
    }

    async fn load(mut page: StatusPage) -> laravel::Result<Self> {
        page.load((StatusPage::monitors, StatusPage::services.with(PageService::roles)))
            .await?;

        Self::new(page)
    }
}

pub async fn index() -> laravel::Result<Json<Vec<StatusPageResource>>> {
    let pages = StatusPage::query()
        .with((StatusPage::monitors, StatusPage::services.with(PageService::roles)))
        .order_by(StatusPage::name.asc())
        .order_by(StatusPage::id.asc())
        .get()
        .await?;

    Ok(Json(
        pages
            .into_iter()
            .map(StatusPageResource::new)
            .collect::<laravel::Result<_>>()?,
    ))
}

pub async fn store(Valid(form): Valid<StatusPageForm>) -> laravel::Result<(StatusCode, Json<StatusPageResource>)> {
    let page = status_page_actions::create(form.settings()).await?;
    logs::record(Event::StatusPageCreated).on(&page).await?;

    Ok((StatusCode::CREATED, Json(StatusPageResource::load(page).await?)))
}

pub async fn show(status_page: StatusPage) -> laravel::Result<Json<StatusPageResource>> {
    Ok(Json(StatusPageResource::load(status_page).await?))
}

pub async fn update(
    status_page: StatusPage,
    Valid(form): Valid<StatusPageForm>,
) -> laravel::Result<Json<StatusPageResource>> {
    let page = status_page_actions::update(status_page, form.settings()).await?;
    logs::record(Event::StatusPageUpdated).on(&page).await?;

    Ok(Json(StatusPageResource::load(page).await?))
}

pub async fn destroy(status_page: StatusPage) -> laravel::Result<StatusCode> {
    let entry = logs::record(Event::StatusPageDeleted).on(&status_page);
    status_page_actions::delete(status_page).await?;
    entry.await?;

    Ok(StatusCode::NO_CONTENT)
}
