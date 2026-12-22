use laravel::str::Uuid;

use crate::actions::services;
use crate::automations::events::{EventType, SAMPLE};
use crate::models::{Monitor, MonitorStatus, RecordedEvent, Service};

/// What an event happened to, as it is now. Flows are matched to it, and a run is about it.
#[derive(Clone, Debug)]
pub enum Subject {
    Monitor(Box<Monitor>),
    /// With its roles and their monitors loaded.
    Service(Box<Service>),
}

impl Subject {
    pub const MONITOR: &'static str = "monitor";
    pub const SERVICE: &'static str = "service";

    /// The subject of an event, or `None` when it was deleted since or is of a kind flows do not handle.
    pub async fn of(event: &RecordedEvent) -> laravel::Result<Option<Subject>> {
        let Some(id) = event.subject_id else {
            return Ok(None);
        };
        let is_about_service = EventType::named(&event.kind).is_some_and(EventType::is_about_service);

        match event.subject_type.as_str() {
            Self::SERVICE => Self::service(id).await,
            SAMPLE if is_about_service => Self::service(id).await,
            Self::MONITOR | SAMPLE => Ok(Monitor::find(id).await?.map(Box::new).map(Subject::Monitor)),
            _ => Ok(None),
        }
    }

    async fn service(id: Uuid) -> laravel::Result<Option<Subject>> {
        let Some(mut service) = Service::find(id).await? else {
            return Ok(None);
        };
        services::load(&mut service).await?;

        Ok(Some(Subject::Service(Box::new(service))))
    }

    pub fn id(&self) -> Uuid {
        match self {
            Subject::Monitor(monitor) => monitor.id,
            Subject::Service(service) => service.id,
        }
    }

    pub fn name(&self) -> &str {
        match self {
            Subject::Monitor(monitor) => &monitor.name,
            Subject::Service(service) => &service.name,
        }
    }

    pub fn monitor(&self) -> Option<&Monitor> {
        match self {
            Subject::Monitor(monitor) => Some(monitor),
            Subject::Service(_) => None,
        }
    }

    /// The monitor itself, or every monitor that plays a role in the service.
    pub fn monitors(&self) -> Vec<&Monitor> {
        match self {
            Subject::Monitor(monitor) => vec![monitor],
            Subject::Service(service) => service
                .roles
                .iter()
                .flat_map(|role| role.members.iter().map(|member| &*member.monitor))
                .collect(),
        }
    }

    pub fn is_down(&self) -> bool {
        self.monitor()
            .is_some_and(|monitor| monitor.status == MonitorStatus::Down)
    }
}
