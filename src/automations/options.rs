use std::collections::{BTreeMap, HashSet};

use laravel::str::Uuid;
use laravel::time::Timestamp;
use serde::Serialize;

use crate::automations::catalog::NodeKind;
use crate::automations::events::{self, EventType, Payload};
use crate::automations::messages;
use crate::models::{
    ChannelKind, Monitor, MonitorEnvironment, MonitorGroup, NotificationChannel, ProbeKind, RecordedEvent, Service,
    Tag, TagColor,
};

/// Everything the editor lets a node point at, and recent events to try a flow on.
#[derive(Clone, Debug, Serialize)]
pub struct EditorOptions {
    pub channels: Vec<ChannelOption>,
    pub monitors: Vec<MonitorOption>,
    pub groups: Vec<Named>,
    pub tags: Vec<Colored>,
    pub environments: Vec<Colored>,
    pub services: Vec<Named>,
    pub samples: Vec<EventSample>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ChannelOption {
    pub id: Uuid,
    pub name: String,
    pub kind: ChannelKind,
    pub enabled: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct MonitorOption {
    pub id: Uuid,
    pub name: String,
    pub kind: ProbeKind,
}

#[derive(Clone, Debug, Serialize)]
pub struct Named {
    pub id: Uuid,
    pub name: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct Colored {
    pub id: Uuid,
    pub name: String,
    pub color: TagColor,
}

/// A recent real event, offered for test runs and message previews.
#[derive(Clone, Debug, Serialize)]
pub struct EventSample {
    pub id: Uuid,
    /// The trigger the event starts, which is how the pages name events.
    #[serde(rename = "type")]
    pub kind: Option<NodeKind>,
    pub monitor: Option<Named>,
    pub service: Option<Named>,
    pub occurred_at: Timestamp,
    pub variables: BTreeMap<String, String>,
}

const SAMPLES: u64 = 20;

impl EditorOptions {
    pub async fn load() -> laravel::Result<Self> {
        let channels = NotificationChannel::query()
            .order_by(NotificationChannel::name.asc())
            .order_by(NotificationChannel::id.asc())
            .get()
            .await?;
        let monitors = Monitor::query()
            .order_by(Monitor::name.asc())
            .order_by(Monitor::id.asc())
            .get()
            .await?;
        let groups = MonitorGroup::query().order_by(MonitorGroup::name.asc()).get().await?;
        let tags = Tag::query().order_by(Tag::name.asc()).get().await?;
        let environments = MonitorEnvironment::query()
            .order_by(MonitorEnvironment::name.asc())
            .get()
            .await?;
        let services = Service::query().order_by(Service::name.asc()).get().await?;
        let samples = events::recent(&EventType::ALL, SAMPLES).await?;

        Ok(Self {
            channels: channels
                .into_iter()
                .map(|channel| ChannelOption {
                    id: channel.id,
                    name: channel.name,
                    kind: channel.kind,
                    enabled: channel.enabled,
                })
                .collect(),
            monitors: monitors
                .into_iter()
                .map(|monitor| MonitorOption {
                    id: monitor.id,
                    kind: monitor.probe.kind(),
                    name: monitor.name,
                })
                .collect(),
            groups: groups
                .into_iter()
                .map(|group| Named {
                    id: group.id,
                    name: group.name,
                })
                .collect(),
            tags: tags
                .into_iter()
                .map(|tag| Colored {
                    id: tag.id,
                    name: tag.name,
                    color: tag.color,
                })
                .collect(),
            environments: environments
                .into_iter()
                .map(|environment| Colored {
                    id: environment.id,
                    name: environment.name,
                    color: environment.color,
                })
                .collect(),
            services: services
                .into_iter()
                .map(|service| Named {
                    id: service.id,
                    name: service.name,
                })
                .collect(),
            samples: samples.iter().map(EventSample::of).collect(),
        })
    }

    /// What a graph may refer to, for validating it.
    pub fn references(&self) -> References {
        References {
            channels: self.channels.iter().map(|channel| channel.id).collect(),
            disabled_channels: self
                .channels
                .iter()
                .filter(|channel| !channel.enabled)
                .map(|channel| channel.id)
                .collect(),
            monitors: self.monitors.iter().map(|monitor| monitor.id).collect(),
            groups: self.groups.iter().map(|group| group.id).collect(),
            tags: self.tags.iter().map(|tag| tag.id).collect(),
            environments: self.environments.iter().map(|environment| environment.id).collect(),
            services: self.services.iter().map(|service| service.id).collect(),
        }
    }
}

impl EventSample {
    pub fn of(event: &RecordedEvent) -> Self {
        let payload = Payload::of(event);

        Self {
            id: event.id,
            kind: EventType::named(&event.kind).map(NodeKind::of_event),
            monitor: payload
                .monitor
                .zip(event.monitor_id)
                .map(|(monitor, id)| Named { id, name: monitor.name }),
            service: payload
                .service
                .zip(event.service_id())
                .map(|(service, id)| Named { id, name: service.name }),
            occurred_at: event.occurred_at,
            variables: messages::values(event, laravel::now().timestamp()),
        }
    }
}

/// The ids that exist, so a graph pointing at a deleted channel or tag is caught before it is published.
#[derive(Clone, Debug, Default)]
pub struct References {
    pub channels: HashSet<Uuid>,
    pub disabled_channels: HashSet<Uuid>,
    pub monitors: HashSet<Uuid>,
    pub groups: HashSet<Uuid>,
    pub tags: HashSet<Uuid>,
    pub environments: HashSet<Uuid>,
    pub services: HashSet<Uuid>,
}

impl References {
    pub async fn load() -> laravel::Result<Self> {
        Ok(Self {
            channels: ids(NotificationChannel::query().pluck(NotificationChannel::id).await?),
            disabled_channels: ids(NotificationChannel::query()
                .filter(NotificationChannel::enabled.eq(false))
                .pluck(NotificationChannel::id)
                .await?),
            monitors: ids(Monitor::query().pluck(Monitor::id).await?),
            groups: ids(MonitorGroup::query().pluck(MonitorGroup::id).await?),
            tags: ids(Tag::query().pluck(Tag::id).await?),
            environments: ids(MonitorEnvironment::query().pluck(MonitorEnvironment::id).await?),
            services: ids(Service::query().pluck(Service::id).await?),
        })
    }
}

fn ids(ids: Vec<Uuid>) -> HashSet<Uuid> {
    ids.into_iter().collect()
}
