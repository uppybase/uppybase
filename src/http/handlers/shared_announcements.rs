use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::validation::invalid;
use serde_json::{Value, json};

use crate::actions::coverage::{self, Choices};
use crate::actions::logs::{self, Event};
use crate::actions::shared_announcements::{self as shared_actions, Pages, Seen, Shown, Text};
use crate::actions::{maintenance, outages, page_mails, services};
use crate::http::handlers::maintenance_windows::{ids_in, label_options};
use crate::http::toast;
use crate::models::{Announcement, AnnouncementLevel, SharedAnnouncement, StatusPage};

const PER_PAGE: u64 = 25;

/// One of three ways to say which pages: all that are published, those that show what these labels match, or by hand.
#[laravel::input]
pub struct PagesForm {
    #[serde(default)]
    all_published: bool,
    #[validate(allowed_keys("tags", "groups", "environments", "services"))]
    selector: Option<Choices>,
    #[serde(default)]
    #[validate(max_items(5000))]
    page_ids: Vec<Uuid>,
}

impl PagesForm {
    pub async fn pages(self) -> laravel::Result<Pages> {
        let selector = match &self.selector {
            Some(choices) => coverage::resolve(choices).await?,
            None => None,
        };

        Ok(match (self.all_published, self.selector, selector) {
            (true, None, _) if self.page_ids.is_empty() => Pages::Published,
            (false, Some(_), Some(selector)) if self.page_ids.is_empty() => Pages::Showing(selector),
            (false, Some(_), None) if self.page_ids.is_empty() => Pages::Chosen(Vec::new()),
            (false, None, _) => Pages::Chosen(self.page_ids),
            _ => invalid!("pages" => "Choose the pages in one way."),
        })
    }
}

#[laravel::input]
#[validate(authenticated)]
pub struct SharedAnnouncementForm {
    #[validate(required, max_length(255))]
    title: String,
    #[validate(max_length(5000))]
    body: Option<String>,
    level: AnnouncementLevel,
    #[serde(default)]
    notify_subscribers: bool,
    #[validate]
    pages: PagesForm,
    /// What the preview said when it was sent.
    #[validate]
    shown: Shown,
}

#[laravel::input]
#[validate(authenticated)]
pub struct SharedAnnouncementChanges {
    #[validate(required, max_length(255))]
    title: String,
    #[validate(max_length(5000))]
    body: Option<String>,
    level: AnnouncementLevel,
    #[serde(default)]
    notify_subscribers: bool,
    /// Announcements with a text of their own to replace all the same.
    #[serde(default)]
    #[validate(max_items(50000))]
    overwrite: Vec<Seen>,
}

pub async fn index() -> laravel::Result<Page> {
    let page = SharedAnnouncement::query()
        .order_by(SharedAnnouncement::created_at.desc())
        .order_by(SharedAnnouncement::id.desc())
        .cursor_paginate(PER_PAGE)
        .await?;
    let tallies = shared_actions::tallies(page.items()).await?;

    Ok(inertia::render(
        "announcements/Index",
        props! {
            announcements => page.map(|shared| {
                let tally = tallies.get(&shared.id).copied().unwrap_or_default();

                json!({
                    "id": shared.id,
                    "title": shared.title,
                    "level": shared.level,
                    "created_at": shared.created_at,
                    "tally": tally,
                })
            }),
        },
    ))
}

#[laravel::query]
pub struct CreateQuery {
    /// Starts with the pages that show these monitors, as ids separated by commas.
    monitors: Option<String>,
    /// Starts with the pages that show an outage now.
    #[serde(default)]
    outage: bool,
}

pub async fn create(Query(query): Query<CreateQuery>, request: Request) -> laravel::Result<Page> {
    let monitor_ids: Vec<Uuid> = query
        .monitors
        .iter()
        .flat_map(|ids| ids.split(','))
        .filter_map(|id| id.trim().parse().ok())
        .collect();
    let page_ids: Vec<Uuid> = if query.outage {
        let current = maintenance::current().await?;
        let pages = outages::affected_pages(&services::overview(&current).await?, &current).await?;

        pages.iter().map(|page| page.id).collect()
    } else {
        shared_actions::showing(&monitor_ids).await?
    };
    // Someone who came from somewhere with pages in mind should not find an empty form without a reason.
    let missed = match page_ids.is_empty() {
        true if query.outage => Some("outage"),
        true if !monitor_ids.is_empty() => Some("monitors"),
        _ => None,
    };
    let labelled = request.uri().query().unwrap_or_default();
    let selector = coverage::selecting(
        ids_in(labelled, "tag"),
        ids_in(labelled, "group"),
        ids_in(labelled, "environment"),
    )
    .await?;
    let pages = StatusPage::query()
        .order_by(StatusPage::name.asc())
        .order_by(StatusPage::id.asc())
        .get()
        .await?;

    Ok(inertia::render(
        "announcements/Create",
        props! {
            pages => pages
                .iter()
                .map(|page| json!({
                    "id": page.id,
                    "name": page.name,
                    "slug": page.slug,
                    "custom_domain": page.custom_domain,
                    "published": page.published,
                }))
                .collect::<Vec<_>>(),
            labels => label_options().await?,
            chosen => page_ids,
            missed,
            selector => match &selector {
                Some(selector) => Some(coverage::describe_selector(selector).await?),
                None => None,
            },
        },
    ))
}

pub async fn store(Valid(form): Valid<SharedAnnouncementForm>) -> laravel::Result<Redirect> {
    let text = Text {
        title: form.title,
        body: form.body,
        level: form.level,
    };
    let pages = form.pages.pages().await?;
    let (shared, outcome) = shared_actions::create(text, &pages, &form.shown, form.notify_subscribers).await?;

    logs::record(Event::SharedAnnouncementCreated)
        .on(&shared)
        .with("count", outcome.pages)
        .with("emails", outcome.emails)
        .await?;
    toast::success("shared_announcement_created", &outcome.pages.to_string())?;

    Ok(redirect!(show, shared.id))
}

pub async fn show(shared_announcement: SharedAnnouncement) -> laravel::Result<Page> {
    let announcements = shared_announcement
        .announcements()
        .with(Announcement::status_page)
        .get()
        .await?;
    let page_ids: Vec<Uuid> = announcements.iter().map(|it| it.status_page_id).collect();
    let readers = page_mails::readers(&page_ids).await?;
    let mut copies: Vec<(String, Value)> = announcements
        .iter()
        .map(|announcement| {
            let page = &announcement.status_page;
            let own = !announcement.says_the_same_as(&shared_announcement);

            (
                page.name.to_lowercase(),
                json!({
                    "id": announcement.id,
                    "page": { "id": page.id, "name": page.name, "slug": page.slug, "published": page.published },
                    "resolved_at": announcement.resolved_at,
                    "updated_at": announcement.updated_at,
                    "own": own.then(|| json!({
                        "title": announcement.title,
                        "body": announcement.body,
                        "level": announcement.level,
                    })),
                    "readers": readers.get(&page.id).copied().unwrap_or_default(),
                }),
            )
        })
        .collect();
    copies.sort_by(|(a, _), (b, _)| a.cmp(b));

    Ok(inertia::render(
        "announcements/Show",
        props! {
            announcement => json!({
                "id": shared_announcement.id,
                "title": shared_announcement.title,
                "body": shared_announcement.body,
                "level": shared_announcement.level,
                "resolved_at": shared_announcement.resolved_at,
                "created_at": shared_announcement.created_at,
                "pages": shared_announcement.pages,
            }),
            copies => copies.into_iter().map(|(_, copy)| copy).collect::<Vec<_>>(),
        },
    ))
}

pub async fn update(
    shared_announcement: SharedAnnouncement,
    Valid(form): Valid<SharedAnnouncementChanges>,
) -> laravel::Result<Redirect> {
    let text = Text {
        title: form.title,
        body: form.body,
        level: form.level,
    };
    let (shared, outcome) =
        shared_actions::update(&shared_announcement, text, &form.overwrite, form.notify_subscribers).await?;

    logs::record(Event::SharedAnnouncementUpdated)
        .on(&shared)
        .with("count", outcome.pages)
        .with("left_alone", (outcome.left_alone > 0).then_some(outcome.left_alone))
        .with("emails", outcome.emails)
        .await?;
    toast::success("shared_announcement_updated", &outcome.pages.to_string())?;

    Ok(Redirect::back())
}

pub async fn destroy(shared_announcement: SharedAnnouncement) -> laravel::Result<Redirect> {
    let outcome = shared_actions::delete(&shared_announcement).await?;

    logs::record(Event::SharedAnnouncementDeleted)
        .on(&shared_announcement)
        .with("count", outcome.pages)
        .await?;
    toast::success("shared_announcement_deleted", &outcome.pages.to_string())?;

    Ok(redirect!(index))
}
