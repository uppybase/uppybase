use laravel::prelude::*;
use laravel::time::Timestamp;
use laravel::validation::Sometimes;
use serde::Serialize;

use crate::actions::logs::{self, Event};
use crate::actions::maintenance;
use crate::actions::names;
use crate::actions::services::{self, ServiceSettings};
use crate::http::handlers::api::filters;
use crate::http::handlers::api::references::ensure_known;
use crate::http::handlers::services::{ServiceForm, ServiceSummary};
use crate::models::{ManagedBy, Monitor, Service};

#[derive(Serialize)]
pub struct ServiceResource {
    #[serde(flatten)]
    summary: ServiceSummary,
    muted: bool,
    /// What scripts and tools find it by.
    key: Option<String>,
    managed_by: Option<ManagedBy>,
    created_at: Timestamp,
    updated_at: Timestamp,
}

impl ServiceResource {
    fn new(service: &Service, summary: ServiceSummary) -> Self {
        Self {
            summary,
            muted: service.muted_at.is_some(),
            key: service.key.clone(),
            managed_by: service.managed_by.clone(),
            created_at: service.created_at,
            updated_at: service.updated_at,
        }
    }

    pub async fn load(service: Service) -> laravel::Result<Self> {
        let maintenance = maintenance::current().await?;
        let summary = ServiceSummary::load(&service, &maintenance).await?;

        Ok(Self::new(&service, summary))
    }
}

/// Which services to list: those that match every filter that is given.
#[laravel::query]
pub struct ServiceFilters {
    name: Sometimes<Option<String>>,
    key: Sometimes<Option<String>>,
    managed_by: Sometimes<Option<String>>,
}

/// Services by name, every one of them unless filtered.
pub async fn index(Query(filters): Query<ServiceFilters>) -> laravel::Result<Json<Vec<ServiceResource>>> {
    let name = filters::text("name", &filters.name)?;
    let key = filters::text("key", &filters.key)?;
    let managed_by = filters::managed_by(&filters.managed_by)?;
    let maintenance = maintenance::current().await?;
    let overview = services::overview(&maintenance).await?;
    let services = overview
        .services
        .iter()
        .filter(|service| name.is_none_or(|name| names::is_same(&service.name, name)))
        .filter(|service| key.is_none_or(|key| service.key.as_deref() == Some(key)))
        .filter(|service| managed_by.as_ref().is_none_or(|by| by.is(service.managed_by.as_ref())))
        .map(|service| ServiceResource::new(service, ServiceSummary::new(service, &maintenance, &overview)))
        .collect();

    Ok(Json(services))
}

pub async fn store(Valid(form): Valid<ServiceForm>) -> laravel::Result<(StatusCode, Json<ServiceResource>)> {
    let service = services::create(known(form).await?).await?;
    logs::record(Event::ServiceCreated).on(&service).await?;

    Ok((StatusCode::CREATED, Json(ServiceResource::load(service).await?)))
}

pub async fn show(service: Service) -> laravel::Result<Json<ServiceResource>> {
    Ok(Json(ServiceResource::load(service).await?))
}

pub async fn update(service: Service, Valid(form): Valid<ServiceForm>) -> laravel::Result<Json<ServiceResource>> {
    let saved = services::update(service, known(form).await?).await?;
    saved.log(Event::ServiceCreated, Event::ServiceUpdated).await?;

    Ok(Json(ServiceResource::load(saved.into_inner()).await?))
}

pub async fn destroy(service: Service) -> laravel::Result<StatusCode> {
    let entry = logs::record(Event::ServiceDeleted).on(&service);
    services::delete(service).await?;
    entry.await?;

    Ok(StatusCode::NO_CONTENT)
}

/// The settings in a form, once everything it refers to is known to exist.
pub async fn known(form: ServiceForm) -> laravel::Result<ServiceSettings> {
    let settings = form.settings();
    let members = settings.roles.iter().flat_map(|role| &role.members);
    ensure_known::<Monitor>("roles", "monitors", members.map(|member| member.monitor_id)).await?;
    let dependencies = settings.dependencies.iter().map(|other| other.service_id);
    ensure_known::<Service>("depends_on", "services", dependencies).await?;

    Ok(settings)
}
