use laravel::prelude::*;

use crate::actions::logs::{self, Event};
use crate::actions::services;
use crate::http::toast;
use crate::models::Service;

pub async fn store(mut service: Service) -> laravel::Result<Redirect> {
    services::mute(&mut service).await?;

    logs::record(Event::ServiceMuted).on(&service).await?;
    toast::warning("service_muted", &service.name)?;

    Ok(Redirect::back())
}

pub async fn destroy(mut service: Service) -> laravel::Result<Redirect> {
    services::unmute(&mut service).await?;

    logs::record(Event::ServiceUnmuted).on(&service).await?;
    toast::success("service_unmuted", &service.name)?;

    Ok(Redirect::back())
}
