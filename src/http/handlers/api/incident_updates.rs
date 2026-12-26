use laravel::prelude::*;

use crate::http::handlers::incident_updates::{UpdateForm, delete, service_at};
use crate::models::{Incident, IncidentMessage};

pub async fn index(incident: Incident) -> laravel::Result<Json<Vec<IncidentMessage>>> {
    service_at(&incident).await?;

    let updates = incident
        .messages()
        .order_by(IncidentMessage::posted_at.desc())
        .order_by(IncidentMessage::id.desc())
        .get()
        .await?;

    Ok(Json(updates))
}

pub async fn store(
    incident: Incident,
    Valid(form): Valid<UpdateForm>,
) -> laravel::Result<(StatusCode, Json<IncidentMessage>)> {
    let (update, _) = form.post(&incident).await?;

    Ok((StatusCode::CREATED, Json(update)))
}

pub async fn destroy(incident: Incident, incident_message: IncidentMessage) -> laravel::Result<StatusCode> {
    delete(&incident, incident_message).await?;

    Ok(StatusCode::NO_CONTENT)
}
