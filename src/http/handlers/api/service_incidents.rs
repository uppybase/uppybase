use laravel::prelude::*;

use crate::http::handlers::service_incidents::ReportForm;
use crate::models::{Incident, Service};

pub async fn store(service: Service, Valid(form): Valid<ReportForm>) -> laravel::Result<(StatusCode, Json<Incident>)> {
    Ok((StatusCode::CREATED, Json(form.open(&service).await?)))
}
