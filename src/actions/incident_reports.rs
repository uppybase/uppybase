//! Incidents that people open at a service for trouble its checks do not see, and what the team writes about them.

use laravel::db;
use laravel::model::{create, update};
use laravel::validation::invalid;

use crate::actions::{service_incidents, status_pages};
use crate::models::{Incident, IncidentMessage, ReportedStatus, Service};

pub struct Report {
    pub status: ReportedStatus,
    pub reason: String,
    /// Whether visitors of status pages may read the reason.
    pub public: bool,
    pub by: Option<String>,
}

/// The service reads as reported from here on. The rest follows from that like it does for any outage: the event, the
/// alerts, the services it drags along and the uptime.
pub async fn open(service: &Service, report: Report) -> laravel::Result<Incident> {
    let incident = db::transaction(async |_| {
        service_incidents::lock().await?;

        let has_open = Incident::query()
            .filter(Incident::service_id.eq(service.id) & Incident::resolved_at.is_null())
            .exists()
            .await?;

        if has_open {
            invalid!(status => "This service already has an open incident. Post an update there instead.");
        }

        let mut service = Service::find_or_fail(service.id).await?;
        let reason = report.reason.trim();
        let incident = create!(Incident {
            service_id: service.id,
            // Messages put it in a sentence of their own...
            cause: match reason.trim_end_matches('.') {
                "" => reason,
                cause => cause,
            },
            reported_as: report.status,
            reported_by: report.by.clone(),
            started_at: laravel::now(),
        })
        .await?;

        write(&incident, &report.reason, report.public, report.by.clone()).await?;
        update!(service {
            reported_status: Some(report.status)
        })
        .await?;
        Box::pin(service_incidents::reconcile()).await?;

        Ok(incident)
    })
    .await?;

    status_pages::forget_all().await?;

    Ok(incident)
}

/// Takes back what was reported. When the monitors say the service is down by now, the incident goes on until they
/// recover.
pub async fn close(incident: &Incident) -> laravel::Result<Incident> {
    let incident = db::transaction(async |_| {
        service_incidents::lock().await?;

        let mut incident = Incident::find_or_fail(incident.id).await?;
        let Some(mut service) = service_of(&incident)
            .await?
            .filter(|service| can_close(&incident, service))
        else {
            return Err(laravel::abort(409));
        };

        update!(service { reported_status: None }).await?;

        if incident.reported_as == Some(ReportedStatus::Degraded) {
            update!(incident {
                resolved_at: Some(laravel::now().timestamp())
            })
            .await?;
        }

        Box::pin(service_incidents::reconcile_after_closing(Some(service.id))).await?;

        Incident::find_or_fail(incident.id).await
    })
    .await?;

    status_pages::forget_all().await?;

    Ok(incident)
}

/// What the checks opened, only the checks close.
pub fn can_close(incident: &Incident, service: &Service) -> bool {
    incident.reported_as.is_some() && incident.resolved_at.is_none() && service.reported_status.is_some()
}

pub async fn service_of(incident: &Incident) -> laravel::Result<Option<Service>> {
    match incident.service_id {
        Some(id) => Service::find(id).await,
        None => Ok(None),
    }
}

pub async fn post(
    incident: &Incident,
    body: &str,
    public: bool,
    author: Option<String>,
) -> laravel::Result<IncidentMessage> {
    if incident.resolved_at.is_some() {
        invalid!(body => "This incident is over, so it takes no more updates.");
    }

    let update = write(incident, body, public, author).await?;
    status_pages::forget_all().await?;

    Ok(update)
}

pub async fn delete(update: IncidentMessage) -> laravel::Result<()> {
    update.delete().await?;

    status_pages::forget_all().await
}

async fn write(
    incident: &Incident,
    body: &str,
    is_public: bool,
    author: Option<String>,
) -> laravel::Result<IncidentMessage> {
    create!(IncidentMessage {
        incident_id: incident.id,
        author,
        body: body.trim(),
        is_public,
        posted_at: laravel::now(),
    })
    .await
}
