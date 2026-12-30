//! What the overview of monitors is narrowed to, for the page and for an action on everything it shows.

use laravel::db::Builder;
use serde::Serialize;

use crate::actions::maintenance::{self, Maintenance};
use crate::models::{DisplayStatus, ManagedByFilter, Monitor, MonitorEnvironment, MonitorGroup, Tag};

/// Finds the monitors no tool keeps. The name of a tool holds no space, so none is called this.
pub const BY_HAND: &str = "by hand";

/// Everything that narrows the list. A name that nothing goes by leaves no monitors, rather than all of them.
#[laravel::input]
#[derive(Clone, Debug, Default, Serialize)]
pub struct MonitorFilter {
    #[validate(max_length(64))]
    pub group: Option<String>,
    #[validate(max_length(32))]
    pub environment: Option<String>,
    #[validate(max_length(32))]
    pub tag: Option<String>,
    /// A tool, `tool/scope`, or [`BY_HAND`].
    #[validate(max_length(161))]
    pub managed_by: Option<String>,
    pub status: Option<DisplayStatus>,
    /// Part of the name or of what is checked.
    #[validate(max_length(255))]
    pub search: Option<String>,
}

impl MonitorFilter {
    /// The monitors by name. The status and the search need more than the database knows, so `keeps` looks at those.
    pub fn query(&self) -> Builder<Monitor> {
        let mut monitors = Monitor::query();

        if let Some(name) = &self.group {
            monitors = monitors.has_where(Monitor::group, MonitorGroup::name.eq(name));
        }

        if let Some(name) = &self.environment {
            monitors = monitors.has_where(Monitor::environment, MonitorEnvironment::name.eq(name));
        }

        if let Some(name) = &self.tag {
            monitors = monitors.has_where(Monitor::tags, Tag::name.eq(name));
        }

        monitors = match self.managed_by.as_deref() {
            Some(BY_HAND) => monitors.filter(Monitor::managed_by.is_null()),
            Some(tool) => monitors.filter(ManagedByFilter::parse(tool).matches(Monitor::managed_by)),
            None => monitors,
        };

        monitors.order_by(Monitor::name.asc()).order_by(Monitor::id.asc())
    }

    pub async fn monitors(&self) -> laravel::Result<Vec<Monitor>> {
        let maintenance = maintenance::current().await?;
        let mut monitors = self.query().get().await?;
        monitors.retain(|monitor| self.keeps(monitor, &maintenance));

        Ok(monitors)
    }

    fn keeps(&self, monitor: &Monitor, maintenance: &Maintenance) -> bool {
        let has_status = self
            .status
            .is_none_or(|status| monitor.display_status(maintenance.covers(monitor.id)) == status);

        has_status && self.finds(monitor)
    }

    fn finds(&self, monitor: &Monitor) -> bool {
        let term = self.search.as_deref().unwrap_or_default().trim().to_lowercase();
        let has_term = |text: &str| text.to_lowercase().contains(&term);

        term.is_empty() || has_term(&monitor.name) || monitor.probe.target().is_some_and(|target| has_term(&target))
    }
}
