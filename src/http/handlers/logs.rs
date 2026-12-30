use laravel::db::{Builder, Condition};
use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::str::Uuid;
use serde::{Deserialize, Serialize};

use crate::actions::logs::Subject;
use crate::config::retention::Retention;
use crate::models::{
    ActorKind, LogCategory, LogEntry, LogLevel, MaintenanceWindow, Monitor, MonitorGroup, NotificationChannel, Service,
    StatusPage,
};

const PER_PAGE: u64 = 50;

#[laravel::query]
#[derive(Serialize)]
pub struct IndexQuery {
    tab: Option<Tab>,
    level: Option<LogLevel>,
    /// Who did it: people, API keys or uppybase itself.
    actor: Option<ActorKind>,
    period: Option<Period>,
    /// Part of the name of who did it or what it was about.
    #[validate(max_length(100))]
    search: Option<String>,
    /// Only what happened to this one monitor, channel or other subject.
    subject: Option<Uuid>,
    /// Only what happened to this group and to all that has to do with it.
    group: Option<Uuid>,
}

impl IndexQuery {
    /// The entries these filters leave, newest first.
    pub fn entries(&self) -> Builder<LogEntry> {
        let search = self.search.as_deref().map(str::trim).filter(|term| !term.is_empty());

        LogEntry::query()
            .filter(
                self.tab
                    .and_then(Tab::category)
                    .map(|category| LogEntry::category.eq(category)),
            )
            .filter((self.tab == Some(Tab::Api)).then(|| LogEntry::actor_kind.eq(ActorKind::ApiKey)))
            .filter(self.actor.map(|kind| LogEntry::actor_kind.eq(kind)))
            .filter(self.level.map(|level| LogEntry::level.eq(level)))
            .filter(
                self.period
                    .map(|period| LogEntry::created_at.ge(laravel::now().minus(period.days().days()).timestamp())),
            )
            .filter(self.subject.map(|id| LogEntry::subject_id.eq(id)))
            .filter(self.group.map(is_about_group))
            .filter(search.map(|term| LogEntry::actor_name.contains(term) | LogEntry::subject_name.contains(term)))
            .order_by(LogEntry::created_at.desc())
            .order_by(LogEntry::id.desc())
    }
}

/// Whether an entry is about the group, a monitor or service in it, or a status page that shows one of its monitors.
pub fn is_about_group(id: Uuid) -> Condition {
    let monitors = Monitor::query()
        .filter(Monitor::group_id.eq(id))
        .select_column(Monitor::id);
    let services = Service::query()
        .filter(Service::group_id.eq(id))
        .select_column(Service::id);
    let pages = StatusPage::query()
        .filter(StatusPage::monitors.exists_where(Monitor::group_id.eq(id)))
        .select_column(StatusPage::id);

    LogEntry::subject_id.eq(id)
        | LogEntry::subject_id.is_in(monitors)
        | LogEntry::subject_id.is_in(services)
        | LogEntry::subject_id.is_in(pages)
}

/// The categories of the log, and next to them everything that came in through an API key.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum Tab {
    Check,
    Alert,
    Change,
    Team,
    Api,
    System,
}

impl Tab {
    fn category(self) -> Option<LogCategory> {
        match self {
            Tab::Check => Some(LogCategory::Check),
            Tab::Alert => Some(LogCategory::Alert),
            Tab::Change => Some(LogCategory::Change),
            Tab::Team => Some(LogCategory::Team),
            Tab::System => Some(LogCategory::System),
            Tab::Api => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum)]
pub enum Period {
    #[serde(rename = "24h")]
    Day,
    #[serde(rename = "7d")]
    Week,
    #[serde(rename = "30d")]
    Month,
}

impl Period {
    fn days(self) -> i64 {
        match self {
            Period::Day => 1,
            Period::Week => 7,
            Period::Month => 30,
        }
    }
}

pub async fn index(Query(query): Query<IndexQuery>) -> laravel::Result<Page> {
    let entries = query.entries().cursor_paginate(PER_PAGE).await?.appends(&query);

    let existing = existing_subjects(entries.items()).await?;
    let subject = match query.subject {
        Some(id) => subject_name(id)
            .await?
            .map(|name| serde_json::json!({ "id": id, "name": name })),
        None => None,
    };
    let retention = laravel::config().section::<Retention>().clone();

    Ok(inertia::render(
        "logs/Index",
        props! {
            entries,
            existing,
            tab => query.tab,
            level => query.level,
            actor => query.actor,
            period => query.period,
            search => query.search,
            subject,
            group => match query.group {
                Some(id) => MonitorGroup::find(id).await?,
                None => None,
            },
            retention => serde_json::json!({
                "operational_days": retention.log_days.max(1),
                "audit_days": retention.audit_log_days.max(1),
            }),
        },
    ))
}

/// The name the subject went by most recently, for the filter that narrows the log to it.
async fn subject_name(id: Uuid) -> laravel::Result<Option<String>> {
    let latest = LogEntry::query()
        .filter(LogEntry::subject_id.eq(id))
        .order_by(LogEntry::created_at.desc())
        .order_by(LogEntry::id.desc())
        .first()
        .await?;

    Ok(latest.and_then(|entry| entry.subject_name))
}

/// The subjects on this page that have a page of their own and are still there. An entry about
/// anything else shows the name it kept, without a link.
async fn existing_subjects(entries: &[LogEntry]) -> laravel::Result<Vec<Uuid>> {
    let ids = |kind: &str| -> Vec<Uuid> {
        entries
            .iter()
            .filter(|entry| entry.subject_kind.as_deref() == Some(kind))
            .filter_map(|entry| entry.subject_id)
            .collect()
    };

    let mut existing = Vec::new();
    existing.extend(Monitor::find_many(ids(Monitor::KIND)).await?.iter().map(|it| it.id));
    existing.extend(
        StatusPage::find_many(ids(StatusPage::KIND))
            .await?
            .iter()
            .map(|it| it.id),
    );
    existing.extend(
        NotificationChannel::find_many(ids(NotificationChannel::KIND))
            .await?
            .iter()
            .map(|it| it.id),
    );
    existing.extend(
        MaintenanceWindow::find_many(ids(MaintenanceWindow::KIND))
            .await?
            .iter()
            .map(|it| it.id),
    );
    existing.extend(
        MonitorGroup::find_many(ids(MonitorGroup::KIND))
            .await?
            .iter()
            .map(|it| it.id),
    );

    Ok(existing)
}
