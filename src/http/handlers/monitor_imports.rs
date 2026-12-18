use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::actions::logs::{self, Event};
use crate::actions::monitor_sources;
use crate::actions::monitor_transfer::{self, Entry};
use crate::http::toast;
use crate::models::Monitor;

/// The monitors of an export file, each still as it was written: one broken entry must not sink the rest.
#[laravel::input]
#[validate(authenticated)]
pub struct ImportFile {
    /// Which tool wrote the file; this application itself unless given.
    source: Option<Source>,
    #[validate(required, max_items(500))]
    monitors: Vec<Value>,
    /// The services of this application's own export, made after the monitors they name.
    #[validate(max_items(200))]
    pub services: Option<Vec<Value>>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    #[default]
    Uppybase,
    UptimeKuma,
    Uptimerobot,
}

impl ImportFile {
    /// The file's entries in this application's own format, whichever tool wrote them.
    pub fn entries(self) -> Vec<Entry> {
        match self.source.unwrap_or_default() {
            Source::Uppybase => self.monitors.into_iter().map(Entry::Monitor).collect(),
            Source::UptimeKuma => monitor_sources::uptime_kuma(self.monitors),
            Source::Uptimerobot => monitor_sources::uptimerobot(self.monitors),
        }
    }
}

pub async fn create() -> laravel::Result<Page> {
    Ok(inertia::render(
        "settings/Import",
        props! { monitorCount => Monitor::query().count().await? },
    ))
}

pub async fn store(Valid(mut file): Valid<ImportFile>) -> laravel::Result<Redirect> {
    let services = file.services.take().unwrap_or_default();
    let has_services = !services.is_empty();
    let imported = monitor_transfer::import(file.entries()).await?;
    let services = monitor_transfer::import_services(services).await?;

    logs::record(Event::MonitorsImported)
        .with("count", imported)
        .with("services", services)
        .await?;
    match has_services {
        true => toast::imported(imported, services)?,
        false => toast::success("monitors_imported", &imported.to_string())?,
    }

    Ok(Redirect::back())
}
