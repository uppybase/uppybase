use laravel::prelude::*;

use crate::actions::incident_reports;
use crate::actions::logs::{self, Event};
use crate::http::toast;
use crate::models::{Incident, Service};

/// Closes an incident that someone reported, and says at which service.
pub async fn close(incident: &Incident) -> laravel::Result<(Incident, Service)> {
    let service = incident_reports::service_of(incident)
        .await?
        .ok_or_else(|| laravel::abort(409))?;
    let incident = incident_reports::close(incident).await?;

    logs::record(Event::IncidentClosed)
        .on(&service)
        .with("incident_id", incident.id)
        .await?;

    Ok((incident, service))
}

pub async fn store(incident: Incident) -> laravel::Result<Redirect> {
    let (incident, service) = close(&incident).await?;

    match incident.resolved_at {
        Some(_) => toast::success("incident_closed", &service.name)?,
        None => toast::warning("incident_goes_on", &service.name)?,
    }

    Ok(Redirect::back())
}
