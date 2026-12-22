use crate::automations::events::SAMPLE;
use crate::models::{Monitor, MonitorStatus, RecordedEvent};

/// What an event happened to, as it is now. Flows are matched to it, and a run is about it.
#[derive(Clone, Debug)]
pub enum Subject {
    Monitor(Box<Monitor>),
}

impl Subject {
    pub const MONITOR: &'static str = "monitor";
    pub const SERVICE: &'static str = "service";

    /// The subject of an event, or `None` when it was deleted since or is of a kind flows do not handle.
    pub async fn of(event: &RecordedEvent) -> laravel::Result<Option<Subject>> {
        let Some(id) = event.subject_id else {
            return Ok(None);
        };

        match event.subject_type.as_str() {
            Self::MONITOR | SAMPLE => Ok(Monitor::find(id).await?.map(Box::new).map(Subject::Monitor)),
            _ => Ok(None),
        }
    }

    pub fn name(&self) -> &str {
        match self {
            Subject::Monitor(monitor) => &monitor.name,
        }
    }

    pub fn is_down(&self) -> bool {
        match self {
            Subject::Monitor(monitor) => monitor.status == MonitorStatus::Down,
        }
    }
}
