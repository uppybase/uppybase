use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::validation::Sometimes;
use serde_json::{Value, json};

use crate::actions::identity::{Identity, Key};
use crate::actions::logs::{self, Event};
use crate::actions::mail_settings;
use crate::actions::maintenance;
use crate::actions::page_services::{self, Placement, RolePlacement};
use crate::actions::page_subscribers;
use crate::actions::services;
use crate::actions::status_pages::{self as status_page_actions, StatusPageSettings};
use crate::http::handlers::{status_page_badges, status_page_monitor_badges};
use crate::http::middleware::host_of;
use crate::http::toast;
use crate::models::{Announcement, ManagedBy, Monitor, PageService, PageTheme, StatusPage};

#[laravel::input]
#[validate(authenticated)]
pub struct StatusPageForm {
    #[validate(required, max_length(255))]
    name: String,
    #[transform(lowercase)]
    #[validate(required, max_length(63), regex(r"\A[a-z0-9]+(-[a-z0-9]+)*\z"))]
    slug: String,
    #[validate(max_length(500))]
    description: Option<String>,
    published: Option<bool>,
    monitor_ids: Option<Vec<Uuid>>,
    #[validate(max_items(200))]
    services: Option<Vec<PageServiceForm>>,
    #[transform(lowercase)]
    #[validate(
        max_length(253),
        regex(r"\A(?:[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?\.)+[a-z](?:[a-z0-9-]{0,61}[a-z0-9])?\z")
            .message("Enter a domain name such as status.example.com, without https://, a path or a port.")
    )]
    custom_domain: Option<String>,
    #[validate(
        url,
        max_length(2048),
        regex(r"\Ahttps://").message("Enter an https:// address, so the logo also loads on a secure page.")
    )]
    logo_url: Option<String>,
    theme: Option<PageTheme>,
    #[validate(max_length(500))]
    footer_text: Option<String>,
    subscriptions_enabled: Option<bool>,
    outage_mails_enabled: Option<bool>,
    /// What scripts and tools find it by. Omitted keeps it, `null` clears it.
    #[validate(Key)]
    key: Sometimes<Option<String>>,
    managed_by: Sometimes<Option<ManagedBy>>,
}

#[laravel::input]
pub struct PageServiceForm {
    id: Uuid,
    #[validate(max_length(64), label = "public name")]
    public_name: Option<String>,
    /// The roles visitors may see.
    #[serde(default)]
    #[validate(max_items(50))]
    roles: Vec<PageServiceRoleForm>,
}

#[laravel::input]
pub struct PageServiceRoleForm {
    id: Uuid,
    #[validate(max_length(64), label = "public name")]
    public_name: Option<String>,
}

pub async fn index() -> laravel::Result<Page> {
    let pages = StatusPage::query()
        .with((StatusPage::monitors, StatusPage::services))
        .order_by(StatusPage::name.asc())
        .order_by(StatusPage::id.asc())
        .get()
        .await?;
    let overalls = status_page_actions::overalls(
        &pages,
        &services::all().await?,
        &services::links().await?,
        &maintenance::current().await?,
    );

    let pages: Vec<Value> = pages
        .iter()
        .zip(overalls)
        .map(|(page, overall)| {
            json!({
                "id": page.id,
                "name": page.name,
                "slug": page.slug,
                "published": page.published,
                "custom_domain": page.custom_domain,
                "managed_by": page.managed_by,
                "monitors_count": page.monitors.len(),
                "services_count": page.services.len(),
                "overall": overall,
            })
        })
        .collect();

    Ok(inertia::render("status-pages/Index", props! { pages }))
}

pub async fn create() -> laravel::Result<Page> {
    Ok(inertia::render(
        "status-pages/Create",
        props! {
            page => json!({ "name": "", "slug": "", "description": "", "published": true, "monitor_ids": [], "services": [], "custom_domain": "", "logo_url": "", "theme": "auto", "footer_text": "", "subscriptions_enabled": false, "outage_mails_enabled": false }),
            monitors => monitor_options().await?,
            services => service_options().await?,
            app_host => host_of(&laravel::config().app.url),
            mail_configured => mail_settings::is_configured().await?,
        },
    ))
}

pub async fn store(Valid(form): Valid<StatusPageForm>) -> laravel::Result<Redirect> {
    let page = status_page_actions::create(form.settings()).await?;

    logs::record(Event::StatusPageCreated).on(&page).await?;
    toast::success("status_page_created", &page.name)?;

    Ok(redirect!(index))
}

pub async fn edit(mut status_page: StatusPage) -> laravel::Result<Page> {
    let placed = status_page_actions::in_page_order(&status_page).await?;
    status_page.load(StatusPage::services.with(PageService::roles)).await?;
    let monitor_ids: Vec<Uuid> = placed.iter().map(|monitor| monitor.id).collect();
    let mut monitor_badges = Vec::with_capacity(placed.len());
    for monitor in &placed {
        monitor_badges.push(json!({
            "name": monitor.name,
            "url": route!(status_page_monitor_badges::show, &status_page.slug, monitor.id)?,
        }));
    }
    let announcements = status_page
        .announcements()
        .order_by(Announcement::created_at.desc())
        .order_by(Announcement::id.desc())
        .limit(50)
        .get()
        .await?;
    let announcements: Vec<Value> = announcements
        .iter()
        .map(|announcement| {
            json!({
                "id": announcement.id,
                "title": announcement.title,
                "body": announcement.body,
                "level": announcement.level,
                "resolved_at": announcement.resolved_at,
                "created_at": announcement.created_at,
                "shared_announcement_id": announcement.shared_announcement_id,
            })
        })
        .collect();

    Ok(inertia::render(
        "status-pages/Edit",
        props! {
            managedBy => &status_page.managed_by,
            page => json!({
                "id": status_page.id,
                "name": status_page.name,
                "slug": status_page.slug,
                "description": status_page.description,
                "published": status_page.published,
                "monitor_ids": monitor_ids,
                "services": page_services::placements(&status_page),
                "custom_domain": status_page.custom_domain,
                "logo_url": status_page.logo_url,
                "theme": status_page.theme,
                "footer_text": status_page.footer_text,
                "subscriptions_enabled": status_page.subscriptions_enabled,
                "outage_mails_enabled": status_page.outage_mails_enabled,
            }),
            monitors => monitor_options().await?,
            services => service_options().await?,
            app_host => host_of(&laravel::config().app.url),
            mail_configured => mail_settings::is_configured().await?,
            subscribers => page_subscribers::count(&status_page).await?,
            announcements,
            badges => json!({
                "page": route!(status_page_badges::show, &status_page.slug)?,
                "monitors": monitor_badges,
            }),
        },
    ))
}

pub async fn update(status_page: StatusPage, Valid(form): Valid<StatusPageForm>) -> laravel::Result<Redirect> {
    let saved = status_page_actions::update(status_page, form.settings()).await?;

    saved.log(Event::StatusPageCreated, Event::StatusPageUpdated).await?;
    let status_page = saved.into_inner();
    toast::success("status_page_updated", &status_page.name)?;

    Ok(redirect!(index))
}

pub async fn destroy(status_page: StatusPage) -> laravel::Result<Redirect> {
    let entry = logs::record(Event::StatusPageDeleted).on(&status_page);
    toast::success("status_page_deleted", &status_page.name)?;
    status_page_actions::delete(status_page).await?;
    entry.await?;

    Ok(redirect!(index))
}

impl StatusPageForm {
    pub fn settings(self) -> StatusPageSettings {
        StatusPageSettings {
            identity: Identity::new(&self.key, &self.managed_by),
            name: self.name,
            slug: self.slug,
            description: self.description,
            published: self.published,
            monitor_ids: self.monitor_ids,
            services: self.services.map(|services| {
                services
                    .into_iter()
                    .map(|service| Placement {
                        id: service.id,
                        public_name: service.public_name,
                        roles: service
                            .roles
                            .into_iter()
                            .map(|role| RolePlacement {
                                id: role.id,
                                public_name: role.public_name,
                            })
                            .collect(),
                    })
                    .collect()
            }),
            custom_domain: self.custom_domain,
            logo_url: self.logo_url,
            theme: self.theme,
            footer_text: self.footer_text,
            subscriptions_enabled: self.subscriptions_enabled,
            outage_mails_enabled: self.outage_mails_enabled,
        }
    }
}

async fn service_options() -> laravel::Result<Vec<Value>> {
    let services = services::all().await?;

    Ok(services
        .iter()
        .map(|service| {
            let mut roles: Vec<_> = service.roles.iter().collect();
            roles.sort_by_key(|role| (role.position, role.id));

            json!({
                "id": service.id,
                "name": service.name,
                "roles": roles
                    .iter()
                    .map(|role| json!({ "id": role.id, "name": role.name }))
                    .collect::<Vec<_>>(),
            })
        })
        .collect())
}

pub async fn monitor_options() -> laravel::Result<Vec<Value>> {
    let monitors = Monitor::query()
        .with((Monitor::group, Monitor::tags))
        .order_by(Monitor::name.asc())
        .order_by(Monitor::id.asc())
        .get()
        .await?;

    Ok(monitors
        .iter()
        .map(|monitor| {
            json!({
                "id": monitor.id,
                "name": monitor.name,
                "kind": monitor.probe.kind(),
                "group": monitor.group.as_ref().map(|group| &group.name),
                "tags": monitor.tags.iter().map(|tag| &tag.name).collect::<Vec<_>>(),
            })
        })
        .collect())
}
