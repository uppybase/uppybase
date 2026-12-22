use laravel::prelude::*;
use laravel::time::Timestamp;
use serde::Serialize;

use crate::actions::logs::{self, Event};
use crate::actions::maintenance;
use crate::actions::services;
use crate::http::handlers::services::{ServiceForm, ServiceSummary};
use crate::models::Service;

#[derive(Serialize)]
pub struct ServiceResource {
    #[serde(flatten)]
    summary: ServiceSummary,
    created_at: Timestamp,
    updated_at: Timestamp,
}

impl ServiceResource {
    pub async fn load(service: Service) -> laravel::Result<Self> {
        let maintenance = maintenance::current().await?;

        Ok(Self {
            summary: ServiceSummary::load(&service, &maintenance).await?,
            created_at: service.created_at,
            updated_at: service.updated_at,
        })
    }
}

/// Every service, by name.
pub async fn index() -> laravel::Result<Json<Vec<ServiceResource>>> {
    let maintenance = maintenance::current().await?;
    let overview = services::overview(&maintenance).await?;
    let services = overview
        .services
        .iter()
        .map(|service| ServiceResource {
            summary: ServiceSummary::new(service, &maintenance, &overview),
            created_at: service.created_at,
            updated_at: service.updated_at,
        })
        .collect();

    Ok(Json(services))
}

pub async fn store(Valid(form): Valid<ServiceForm>) -> laravel::Result<(StatusCode, Json<ServiceResource>)> {
    let service = services::create(form.settings()).await?;
    logs::record(Event::ServiceCreated).on(&service).await?;

    Ok((StatusCode::CREATED, Json(ServiceResource::load(service).await?)))
}

pub async fn show(service: Service) -> laravel::Result<Json<ServiceResource>> {
    Ok(Json(ServiceResource::load(service).await?))
}

pub async fn update(service: Service, Valid(form): Valid<ServiceForm>) -> laravel::Result<Json<ServiceResource>> {
    let service = services::update(service, form.settings()).await?;
    logs::record(Event::ServiceUpdated).on(&service).await?;

    Ok(Json(ServiceResource::load(service).await?))
}

pub async fn destroy(service: Service) -> laravel::Result<StatusCode> {
    let entry = logs::record(Event::ServiceDeleted).on(&service);
    services::delete(service).await?;
    entry.await?;

    Ok(StatusCode::NO_CONTENT)
}
