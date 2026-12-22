use laravel::prelude::*;

use crate::actions::logs::{self, Event};
use crate::actions::services;
use crate::http::handlers::api::services::ServiceResource;
use crate::models::Service;

pub async fn store(mut service: Service) -> laravel::Result<Json<ServiceResource>> {
    services::mute(&mut service).await?;
    logs::record(Event::ServiceMuted).on(&service).await?;

    Ok(Json(ServiceResource::load(service).await?))
}

pub async fn destroy(mut service: Service) -> laravel::Result<Json<ServiceResource>> {
    services::unmute(&mut service).await?;
    logs::record(Event::ServiceUnmuted).on(&service).await?;

    Ok(Json(ServiceResource::load(service).await?))
}
