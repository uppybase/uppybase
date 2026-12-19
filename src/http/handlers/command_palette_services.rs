use laravel::prelude::*;
use laravel::str::Uuid;
use serde::Serialize;

use crate::actions::maintenance;
use crate::actions::services;
use crate::models::ServiceStatus;

#[derive(Serialize)]
pub struct PaletteService {
    id: Uuid,
    name: String,
    status: ServiceStatus,
    group: Option<String>,
}

/// The services the command palette can jump to, fetched when it opens.
pub async fn show() -> laravel::Result<Json<Vec<PaletteService>>> {
    let maintenance = maintenance::current().await?;
    let overview = services::overview(&maintenance).await?;
    let services = overview
        .services
        .iter()
        .map(|service| PaletteService {
            id: service.id,
            name: service.name.clone(),
            status: overview.reading(service.id).status,
            group: service.group.as_ref().map(|group| group.name.clone()),
        })
        .collect();

    Ok(Json(services))
}
