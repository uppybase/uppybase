use laravel::db::{Builder, Condition};
use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::actions::incident_reports::can_close;
use crate::actions::page_mails;
use crate::actions::services::{self, ServiceRef};
use crate::automations::events::EventType;
use crate::http::handlers::monitors::readable_by;
use crate::models::{
    AffectedService, AlertDelivery, ChannelKind, CheckResult, DeliveryKind, DeliveryStatus, Incident, IncidentMessage,
    Monitor, MonitorEnvironment, MonitorGroup, RecordedEvent, ReportedStatus, Service, ServiceStatus, Tag, User,
};

/// How many incidents the list starts with, and how many each "show more" adds.
const LISTED: u64 = 100;
/// Beyond this the page gets slow; the export has the rest.
const MOST_LISTED: u64 = 1_000;
const TIMELINE_RESULTS: u64 = 300;
/// How far around an incident its timeline reaches, to show the checks leading up to it and the recovery.
const MARGIN_MINUTES: i64 = 10;
/// A monitor retries at most ten times, so the run of failures that opens an incident is never longer.
const LEADING_FAILURES: u64 = 11;

/// One step in the story of an incident, in the order things happened.
#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Step {
    /// A check failed while the monitor still had retries left; the first of them is where the trouble began.
    FailedCheck {
        at: Timestamp,
        message: Option<String>,
        first: bool,
    },
    /// Someone opened the incident themselves.
    Reported {
        at: Timestamp,
        by: Option<String>,
        status: ReportedStatus,
    },
    /// Something the team wrote about it.
    Update {
        at: Timestamp,
        id: Uuid,
        author: Option<String>,
        body: String,
        public: bool,
    },
    Down {
        at: Timestamp,
        cause: Option<String>,
    },
    Alert {
        at: Timestamp,
        event: String,
        channel_name: String,
        channel_kind: ChannelKind,
        /// What the alert said: the first alert, a reminder, an escalation, a recovery.
        alert: DeliveryKind,
        status: DeliveryStatus,
        /// Only admins get to read it, as it may quote what the channel answered.
        error: Option<String>,
    },
    Recovered {
        at: Timestamp,
    },
    /// A monitor of the service went down, or came back.
    Monitor {
        at: Timestamp,
        incident_id: Uuid,
        name: String,
        recovered: bool,
        cause: Option<String>,
    },
    /// The incident started to drag another service along, or stopped doing so.
    Affected {
        at: Timestamp,
        service: ServiceRef,
        status: ServiceStatus,
        ended: bool,
    },
}

impl Step {
    fn at(&self) -> Timestamp {
        match self {
            Step::FailedCheck { at, .. }
            | Step::Reported { at, .. }
            | Step::Update { at, .. }
            | Step::Down { at, .. }
            | Step::Alert { at, .. }
            | Step::Recovered { at }
            | Step::Monitor { at, .. }
            | Step::Affected { at, .. } => *at,
        }
    }
}

#[laravel::query]
pub struct IndexQuery {
    /// Only incidents that are still unresolved.
    #[default]
    open: bool,
    monitor: Option<Uuid>,
    /// The names of what the monitors of the incidents are in or wear, as in the monitor overview.
    group: Option<String>,
    tag: Option<String>,
    environment: Option<String>,
    period: Option<Period>,
    /// How many to list, once someone asked for more than the first lot.
    shown: Option<u64>,
}

/// The query with its names looked up. One that no longer exists filters nothing, as in the monitor overview.
pub struct Filters {
    open: bool,
    monitor: Option<Uuid>,
    group: Option<MonitorGroup>,
    tag: Option<Tag>,
    environment: Option<MonitorEnvironment>,
    period: Option<Period>,
}

impl IndexQuery {
    pub async fn filters(&self) -> laravel::Result<Filters> {
        Ok(Filters {
            open: self.open,
            monitor: self.monitor,
            group: match &self.group {
                Some(name) => MonitorGroup::first_where(MonitorGroup::name.eq(name)).await?,
                None => None,
            },
            tag: match &self.tag {
                Some(name) => Tag::first_where(Tag::name.eq(name)).await?,
                None => None,
            },
            environment: match &self.environment {
                Some(name) => MonitorEnvironment::first_where(MonitorEnvironment::name.eq(name)).await?,
                None => None,
            },
            period: self.period,
        })
    }

    fn shown(&self) -> u64 {
        self.shown.unwrap_or(LISTED).clamp(LISTED, MOST_LISTED)
    }
}

impl Filters {
    pub fn of_group(group: MonitorGroup, open: bool) -> Self {
        Self {
            open,
            monitor: None,
            group: Some(group),
            tag: None,
            environment: None,
            period: None,
        }
    }

    /// The incidents these filters leave, newest first.
    pub fn incidents(&self) -> Builder<Incident> {
        Incident::query()
            .with((Incident::monitor, Incident::service))
            .filter(self.open.then(|| Incident::resolved_at.is_null()))
            .filter(self.monitor.map(|id| Incident::monitor_id.eq(id)))
            .filter(self.is_about_these_monitors())
            .filter(
                self.period
                    .map(|period| Incident::started_at.ge(laravel::now().minus(period.days().days()).timestamp())),
            )
            .order_by(Incident::started_at.desc())
            .order_by(Incident::id.desc())
    }

    /// Whether an incident is about a monitor in the group, with the tag and in the environment. A service incident
    /// is when such a monitor is part of it, or when only a group is asked for and the service itself is in it.
    fn is_about_these_monitors(&self) -> Option<Condition> {
        if self.group.is_none() && self.tag.is_none() && self.environment.is_none() {
            return None;
        }

        let monitors = Monitor::query()
            .filter(self.group.as_ref().map(|group| Monitor::group_id.eq(group.id)))
            .filter(
                self.tag
                    .as_ref()
                    .map(|tag| Monitor::tags.exists_where(Tag::id.eq(tag.id))),
            )
            .filter(
                self.environment
                    .as_ref()
                    .map(|environment| Monitor::environment_id.eq(environment.id)),
            )
            .select_column(Monitor::id);
        let parts = Incident::query()
            .filter(Incident::parent_incident_id.is_not_null() & Incident::monitor_id.is_in(monitors.clone()))
            .select_column(Incident::parent_incident_id);
        let is_about_them = Incident::monitor_id.is_in(monitors) | Incident::id.is_in(parts);

        Some(match &self.group {
            Some(group) if self.tag.is_none() && self.environment.is_none() => {
                let services = Service::query()
                    .filter(Service::group_id.eq(group.id))
                    .select_column(Service::id);

                is_about_them | Incident::service_id.is_in(services)
            }
            _ => is_about_them,
        })
    }

    /// The same incidents without those that are listed under the service incident they are part of. Looking for one
    /// monitor still finds them, and so does looking for open ones when the service itself recovered.
    pub async fn listed(&self) -> laravel::Result<Builder<Incident>> {
        let incidents = self.incidents();

        if self.monitor.is_some() {
            return Ok(incidents);
        }

        if !self.open {
            return Ok(incidents.filter(Incident::parent_incident_id.is_null()));
        }

        Ok(incidents.filter(is_not_under(open_service_incidents().await?)))
    }

    /// How many unresolved incidents the other filters leave.
    async fn open_count(&self) -> laravel::Result<u64> {
        let open = Filters {
            open: true,
            group: self.group.clone(),
            tag: self.tag.clone(),
            environment: self.environment.clone(),
            ..*self
        };

        open.listed().await?.count().await
    }
}

async fn open_service_incidents() -> laravel::Result<Vec<Uuid>> {
    Incident::query()
        .filter(Incident::service_id.is_not_null() & Incident::resolved_at.is_null())
        .pluck(Incident::id)
        .await
}

fn is_not_under(parents: Vec<Uuid>) -> Condition {
    Incident::parent_incident_id.is_null() | Incident::parent_incident_id.is_not_in(parents)
}

/// How far back the list reaches; without one it lists every incident still kept.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum)]
pub enum Period {
    #[serde(rename = "7d")]
    Week,
    #[serde(rename = "30d")]
    Month,
    #[serde(rename = "90d")]
    Quarter,
}

impl Period {
    fn days(self) -> i64 {
        match self {
            Period::Week => 7,
            Period::Month => 30,
            Period::Quarter => 90,
        }
    }
}

pub async fn index(Query(query): Query<IndexQuery>) -> laravel::Result<Page> {
    let shown = query.shown();
    let filters = query.filters().await?;
    let incidents = filters.listed().await?.limit(shown).get().await?;
    let total = filters.listed().await?.count().await?;
    let open_count = filters.open_count().await?;
    let monitor = match filters.monitor {
        Some(id) => Some(json!({ "id": id, "name": Monitor::find(id).await?.map(|monitor| monitor.name) })),
        None => None,
    };

    let ids: Vec<Uuid> = incidents.iter().map(|incident| incident.id).collect();
    let parts = parts_of(&ids).await?;
    let incidents: Vec<Value> = incidents
        .iter()
        .map(|incident| {
            let mut monitors: Vec<&str> = parts
                .iter()
                .filter(|part| part.parent_incident_id == Some(incident.id))
                .filter_map(|part| part.monitor.as_ref().map(|monitor| monitor.name.as_str()))
                .collect();
            monitors.sort_unstable();
            monitors.dedup();

            let mut summary = summary(incident);
            summary["monitors"] = json!(monitors);

            summary
        })
        .collect();

    Ok(inertia::render(
        "incidents/Index",
        props! {
            incidents,
            open => filters.open,
            openCount => open_count,
            hasMonitors => inertia::lazy(async || Monitor::query().exists().await),
            monitor,
            groups => inertia::lazy(async || {
                MonitorGroup::query().has(MonitorGroup::monitors).order_by(MonitorGroup::name.asc()).pluck(MonitorGroup::name).await
            }),
            group => filters.group.map(|group| group.name),
            tags => inertia::lazy(async || {
                Tag::query().has(Tag::monitors).order_by(Tag::name.asc()).pluck(Tag::name).await
            }),
            tag => filters.tag.map(|tag| tag.name),
            environments => inertia::lazy(async || {
                MonitorEnvironment::query()
                    .has(MonitorEnvironment::monitors)
                    .order_by(MonitorEnvironment::name.asc())
                    .pluck(MonitorEnvironment::name)
                    .await
            }),
            environment => filters.environment.map(|environment| environment.name),
            period => filters.period,
            total,
            more => (total > shown && shown < MOST_LISTED).then(|| shown + LISTED),
        },
    ))
}

pub async fn show(Authenticated(user): Authenticated<User>, mut incident: Incident) -> laravel::Result<Page> {
    incident.load((Incident::monitor, Incident::service)).await?;

    let margin = MARGIN_MINUTES.minutes();
    let until = incident.resolved_at.unwrap_or_else(|| laravel::now().timestamp());
    let results = match incident.monitor.as_ref() {
        Some(monitor) => {
            monitor
                .check_results()
                .filter(
                    CheckResult::checked_at.ge(incident.started_at.checked_sub(margin)?)
                        & CheckResult::checked_at.le(until.checked_add(margin)?),
                )
                .order_by(CheckResult::checked_at.desc())
                .order_by(CheckResult::id.desc())
                .limit(TIMELINE_RESULTS)
                .get()
                .await?
        }
        None => Vec::new(),
    };
    let service = match incident.monitor_id {
        Some(id) => services::by_monitor().await?.remove(&id),
        None => None,
    };

    Ok(inertia::render(
        "incidents/Show",
        props! {
            incident => summary(&incident),
            service,
            group => group_of(&incident).await?,
            parent => parent(&incident).await?,
            affected => affected(&incident).await?,
            timeline => timeline(&incident, user.is_admin()).await?,
            results => readable_by(&user, results),
            reach => match incident.service_id {
                Some(id) => page_mails::reach_of(id).await?,
                None => 0,
            },
        },
    ))
}

/// The group of the monitor or the service.
async fn group_of(incident: &Incident) -> laravel::Result<Option<MonitorGroup>> {
    let monitor = incident.monitor.as_ref().and_then(|monitor| monitor.group_id);
    let service = incident.service.as_ref().and_then(|service| service.group_id);

    match monitor.or(service) {
        Some(id) => MonitorGroup::find(id).await,
        None => Ok(None),
    }
}

/// The incidents of monitors that are part of these service incidents, oldest first.
async fn parts_of(ids: &[Uuid]) -> laravel::Result<Vec<Incident>> {
    Incident::query()
        .with(Incident::monitor)
        .filter(Incident::parent_incident_id.is_in(ids.to_vec()))
        .order_by(Incident::started_at.asc())
        .order_by(Incident::id.asc())
        .get()
        .await
}

/// The service incident this one is part of.
async fn parent(incident: &Incident) -> laravel::Result<Option<Value>> {
    let Some(id) = incident.parent_incident_id else {
        return Ok(None);
    };
    let parent = Incident::query().with(Incident::service).find(id).await?;

    Ok(parent.and_then(|parent| {
        let service = parent.service.as_ref()?;

        Some(json!({ "id": parent.id, "service": service.name }))
    }))
}

async fn stretches(incident: &Incident) -> laravel::Result<Vec<AffectedService>> {
    AffectedService::query()
        .with(AffectedService::service)
        .filter(AffectedService::incident_id.eq(incident.id))
        .order_by(AffectedService::started_at.asc())
        .order_by(AffectedService::id.asc())
        .get()
        .await
}

/// The services the incident dragged along, each once, with the worst it did to them.
async fn affected(incident: &Incident) -> laravel::Result<Vec<Value>> {
    let mut services: Vec<(ServiceRef, ServiceStatus)> = Vec::new();

    for stretch in stretches(incident).await? {
        match services
            .iter_mut()
            .find(|(service, _)| service.id == stretch.service_id)
        {
            Some((_, status)) => *status = stretch.status.max(*status),
            None => services.push((reference(&stretch), stretch.status)),
        }
    }

    Ok(services
        .into_iter()
        .map(|(service, status)| json!({ "id": service.id, "name": service.name, "status": status }))
        .collect())
}

fn reference(stretch: &AffectedService) -> ServiceRef {
    ServiceRef {
        id: stretch.service.id,
        name: stretch.service.name.clone(),
    }
}

/// The story of a service incident: when the service went down and came back, which monitors did, and which other
/// services it dragged along. A reopened incident went down more than once, so that comes from the events.
async fn service_timeline(incident: &Incident) -> laravel::Result<Vec<Step>> {
    let events = RecordedEvent::query()
        .filter(RecordedEvent::incident_id.eq(incident.id))
        .order_by(RecordedEvent::occurred_at.asc())
        .order_by(RecordedEvent::id.asc())
        .get()
        .await?;
    let mut steps: Vec<Step> = Vec::new();

    if let Some(status) = incident.reported_as {
        steps.push(Step::Reported {
            at: incident.started_at,
            by: incident.reported_by.clone(),
            status,
        });
    }

    let updates = incident
        .messages()
        .order_by(IncidentMessage::posted_at.asc())
        .order_by(IncidentMessage::id.asc())
        .get()
        .await?;
    steps.extend(updates.into_iter().map(|update| Step::Update {
        at: update.posted_at,
        id: update.id,
        author: update.author,
        body: update.body,
        public: update.is_public,
    }));

    for part in parts_of(&[incident.id]).await? {
        let Some(monitor) = part.monitor.as_ref() else {
            continue;
        };
        let step = |at: Timestamp, recovered: bool| Step::Monitor {
            at,
            incident_id: part.id,
            name: monitor.name.clone(),
            recovered,
            cause: part.cause.clone().filter(|_| !recovered),
        };

        steps.push(step(part.started_at, false));
        steps.extend(part.resolved_at.map(|at| step(at, true)));
    }

    for event in events {
        if event.kind == EventType::ServiceDown.name() && incident.reported_as.is_none() {
            steps.push(Step::Down {
                at: event.occurred_at,
                cause: incident.cause.clone(),
            });
        } else if event.kind == EventType::ServiceUp.name() {
            steps.push(Step::Recovered { at: event.occurred_at });
        }
    }

    // A service that is only degraded has no event for this incident being over...
    if incident.reported_as == Some(ReportedStatus::Degraded) {
        steps.extend(incident.resolved_at.map(|at| Step::Recovered { at }));
    }

    for stretch in stretches(incident).await? {
        let step = |at: Timestamp, ended: bool| Step::Affected {
            at,
            service: reference(&stretch),
            status: stretch.status,
            ended,
        };

        steps.push(step(stretch.started_at, false));
        steps.extend(stretch.ended_at.map(|at| step(at, true)));
    }

    // Stable, so of what happened in the same moment the monitor comes first, then the service, then who it hit...
    steps.sort_by_key(Step::at);

    Ok(steps)
}

async fn timeline(incident: &Incident, with_errors: bool) -> laravel::Result<Vec<Step>> {
    if incident.service_id.is_some() {
        return service_timeline(incident).await;
    }

    let mut steps: Vec<Step> = leading_failures(incident)
        .await?
        .into_iter()
        .enumerate()
        .map(|(index, result)| Step::FailedCheck {
            at: result.checked_at,
            message: result.message,
            first: index == 0,
        })
        .collect();

    steps.push(Step::Down {
        at: incident.started_at,
        cause: incident.cause.clone(),
    });

    let deliveries = incident
        .alert_deliveries()
        .order_by(AlertDelivery::created_at.asc())
        .order_by(AlertDelivery::id.asc())
        .get()
        .await?;

    steps.extend(deliveries.into_iter().map(|delivery| Step::Alert {
        at: delivery.created_at,
        event: delivery.event,
        channel_name: delivery.channel_name,
        channel_kind: delivery.channel_kind,
        alert: delivery.kind,
        status: delivery.status,
        error: delivery.error.filter(|_| with_errors),
    }));

    if let Some(resolved_at) = incident.resolved_at {
        steps.push(Step::Recovered { at: resolved_at });
    }

    steps.sort_by_key(Step::at);

    Ok(steps)
}

/// The failed checks that used up the retries, oldest first, without the last one: that check is the incident opening.
async fn leading_failures(incident: &Incident) -> laravel::Result<Vec<CheckResult>> {
    let Some(monitor) = incident.monitor.as_ref() else {
        return Ok(Vec::new());
    };
    let before = monitor
        .check_results()
        .filter(CheckResult::checked_at.le(incident.started_at));
    let last_passed_at = before
        .clone()
        .filter(CheckResult::up.eq(true))
        .order_by(CheckResult::checked_at.desc())
        .first()
        .await?
        .map(|result| result.checked_at);

    let mut failures = before
        .filter(CheckResult::up.eq(false))
        .filter(last_passed_at.map(|at| CheckResult::checked_at.gt(at)))
        .order_by(CheckResult::checked_at.desc())
        .order_by(CheckResult::id.desc())
        .limit(LEADING_FAILURES)
        .get()
        .await?;

    if !failures.is_empty() {
        failures.remove(0);
    }
    failures.reverse();

    Ok(failures)
}

pub fn summary(incident: &Incident) -> Value {
    json!({
        "id": incident.id,
        "cause": incident.cause,
        "reported_as": incident.reported_as,
        "reported_by": incident.reported_by,
        "can_close": incident.service.as_ref().is_some_and(|service| can_close(incident, service)),
        "started_at": incident.started_at,
        "resolved_at": incident.resolved_at,
        "monitor": incident.monitor.as_ref().map(|monitor| json!({
            "id": monitor.id,
            "name": monitor.name,
            "kind": monitor.probe.kind(),
            "target": monitor.probe.target(),
            "paused": monitor.paused,
        })),
        "service": incident.service.as_ref().map(|service| json!({ "id": service.id, "name": service.name })),
    })
}
