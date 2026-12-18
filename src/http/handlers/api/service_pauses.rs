use laravel::prelude::*;

use crate::actions::logs::{self, Event};
use crate::actions::services;
use crate::http::handlers::api::services::ServiceResource;
use crate::models::Service;

pub async fn store(service: Service) -> laravel::Result<Json<ServiceResource>> {
    services::pause(&service).await?;
    logs::record(Event::ServicePaused).on(&service).await?;

    Ok(Json(ServiceResource::load(service).await?))
}

pub async fn destroy(service: Service) -> laravel::Result<Json<ServiceResource>> {
    services::resume(&service).await?;
    logs::record(Event::ServiceResumed).on(&service).await?;

    Ok(Json(ServiceResource::load(service).await?))
}
