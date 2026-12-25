use laravel::prelude::*;

use crate::actions::incident_reports;
use crate::actions::logs::{self, Event};
use crate::actions::page_mails;
use crate::http::toast;
use crate::models::{Incident, IncidentMessage, Service};

#[laravel::input]
#[validate(authenticated)]
pub struct UpdateForm {
    #[validate(required, max_length(5000))]
    body: String,
    /// Whether status pages that show the service may show it. Left out, only the team reads it.
    #[serde(default)]
    public: bool,
    /// Whether the subscribers of those pages get it by email too.
    #[serde(default)]
    notify_subscribers: bool,
}

impl UpdateForm {
    pub async fn post(self, incident: &Incident) -> laravel::Result<(IncidentMessage, Service)> {
        let service = service_at(incident).await?;
        let update = incident_reports::post(incident, &self.body, self.public, logs::actor_name()).await?;

        logs::record(Event::IncidentUpdatePosted)
            .on(&service)
            .with("incident_id", incident.id)
            .with("public", update.is_public)
            .await?;
        if self.notify_subscribers {
            page_mails::tell_update(incident, &update).await?;
        }

        Ok((update, service))
    }
}

pub async fn delete(incident: &Incident, update: IncidentMessage) -> laravel::Result<Service> {
    let service = service_at(incident).await?;

    if update.incident_id != incident.id {
        return Err(laravel::abort(404));
    }

    incident_reports::delete(update).await?;
    logs::record(Event::IncidentUpdateDeleted)
        .on(&service)
        .with("incident_id", incident.id)
        .await?;

    Ok(service)
}

/// Only incidents of services have updates.
pub async fn service_at(incident: &Incident) -> laravel::Result<Service> {
    incident_reports::service_of(incident)
        .await?
        .ok_or_else(|| laravel::abort(404))
}

pub async fn store(incident: Incident, Valid(form): Valid<UpdateForm>) -> laravel::Result<Redirect> {
    let (_, service) = form.post(&incident).await?;
    toast::success("incident_update_posted", &service.name)?;

    Ok(Redirect::back())
}

pub async fn destroy(incident: Incident, incident_message: IncidentMessage) -> laravel::Result<Redirect> {
    let service = delete(&incident, incident_message).await?;
    toast::success("incident_update_deleted", &service.name)?;

    Ok(Redirect::back())
}
