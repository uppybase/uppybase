use laravel::prelude::*;

use crate::http::handlers::incident_resolutions::close;
use crate::models::Incident;

pub async fn store(incident: Incident) -> laravel::Result<Json<Incident>> {
    let (incident, _) = close(&incident).await?;

    Ok(Json(incident))
}
