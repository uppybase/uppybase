use laravel::prelude::*;

use crate::actions::incident_reports::{self, Report};
use crate::actions::logs::{self, Event};
use crate::actions::page_mails;
use crate::http::toast;
use crate::models::{Incident, ReportedStatus, Service};

#[laravel::input]
#[validate(authenticated)]
pub struct ReportForm {
    status: ReportedStatus,
    #[validate(required, max_length(255))]
    reason: String,
    /// Whether status pages that show the service may show the reason. Left out, only the team reads it.
    #[serde(default)]
    public: bool,
    /// Whether the subscribers of those pages get the reason by email too.
    #[serde(default)]
    notify_subscribers: bool,
}

impl ReportForm {
    pub async fn open(self, service: &Service) -> laravel::Result<Incident> {
        let notify_subscribers = self.notify_subscribers;
        let report = Report {
            status: self.status,
            reason: self.reason,
            public: self.public,
            by: logs::actor_name(),
        };
        let (status, public) = (report.status, report.public);
        let incident = incident_reports::open(service, report).await?;

        logs::record(Event::IncidentReported)
            .on(service)
            .with("incident_id", incident.id)
            .with("status", status)
            .with("public", public)
            .await?;
        if notify_subscribers && let Some(update) = incident.messages().first().await? {
            page_mails::tell_update(&incident, &update).await?;
        }

        Ok(incident)
    }
}

pub async fn store(service: Service, Valid(form): Valid<ReportForm>) -> laravel::Result<Redirect> {
    let incident = form.open(&service).await?;
    toast::warning("incident_reported", &service.name)?;

    Ok(Redirect::to(route!(super::incidents::show, &incident)?))
}
