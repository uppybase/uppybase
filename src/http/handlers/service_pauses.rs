use laravel::prelude::*;

use crate::actions::logs::{self, Event};
use crate::actions::services;
use crate::http::toast;
use crate::models::Service;

pub async fn store(service: Service) -> laravel::Result<Redirect> {
    services::pause(&service).await?;

    logs::record(Event::ServicePaused).on(&service).await?;
    toast::warning("service_paused", &service.name)?;

    Ok(Redirect::back())
}

pub async fn destroy(service: Service) -> laravel::Result<Redirect> {
    services::resume(&service).await?;

    logs::record(Event::ServiceResumed).on(&service).await?;
    toast::success("service_resumed", &service.name)?;

    Ok(Redirect::back())
}
