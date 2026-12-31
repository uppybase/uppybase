//! Records by the key a script or tool gave them, so it can keep them without knowing their ids.

use laravel::model::Model;
use laravel::prelude::*;
use laravel::str::Uuid;

use crate::actions::identity;

async fn id_of<M: Model<Key = Uuid>>(key: &str) -> laravel::Result<Uuid> {
    identity::find::<M>(key).await?.or_abort(404)
}

pub mod monitors {
    use laravel::prelude::*;

    use crate::actions::logs::Event;
    use crate::actions::monitors;
    use crate::http::handlers::api::monitors::{MonitorInput, MonitorResource};
    use crate::models::Monitor;

    pub async fn show(Params(key): Params<String>) -> laravel::Result<Json<MonitorResource>> {
        let record = Monitor::find_or_fail(super::id_of::<Monitor>(&key).await?).await?;

        Ok(Json(MonitorResource::new(record).await?))
    }

    pub async fn update(
        Params(key): Params<String>,
        Valid(form): Valid<MonitorInput>,
    ) -> laravel::Result<(StatusCode, Json<MonitorResource>)> {
        let saved = monitors::put(&key, |stored| {
            let mut settings = form.settings(stored.map(|stored| &*stored.probe))?;
            settings.identity = settings.identity.at(&key)?;

            Ok(settings)
        })
        .await?;
        saved.log(Event::MonitorCreated, Event::MonitorUpdated).await?;

        Ok((saved.status(), Json(MonitorResource::new(saved.into_inner()).await?)))
    }
}

pub mod services {
    use laravel::prelude::*;

    use crate::actions::logs::Event;
    use crate::actions::services;
    use crate::http::handlers::api::services::{ServiceResource, known};
    use crate::http::handlers::services::ServiceForm;
    use crate::models::Service;

    pub async fn show(Params(key): Params<String>) -> laravel::Result<Json<ServiceResource>> {
        let record = Service::find_or_fail(super::id_of::<Service>(&key).await?).await?;

        Ok(Json(ServiceResource::load(record).await?))
    }

    pub async fn update(
        Params(key): Params<String>,
        Valid(form): Valid<ServiceForm>,
    ) -> laravel::Result<(StatusCode, Json<ServiceResource>)> {
        let mut settings = known(form).await?;
        settings.identity = settings.identity.at(&key)?;
        let saved = services::put(&key, settings).await?;
        saved.log(Event::ServiceCreated, Event::ServiceUpdated).await?;

        Ok((saved.status(), Json(ServiceResource::load(saved.into_inner()).await?)))
    }
}

pub mod status_pages {
    use laravel::prelude::*;

    use crate::actions::logs::Event;
    use crate::actions::status_pages;
    use crate::http::handlers::api::status_pages::{StatusPageResource, known};
    use crate::http::handlers::status_pages::StatusPageForm;
    use crate::models::StatusPage;

    pub async fn show(Params(key): Params<String>) -> laravel::Result<Json<StatusPageResource>> {
        let record = StatusPage::find_or_fail(super::id_of::<StatusPage>(&key).await?).await?;

        Ok(Json(StatusPageResource::load(record).await?))
    }

    pub async fn update(
        Params(key): Params<String>,
        Valid(form): Valid<StatusPageForm>,
    ) -> laravel::Result<(StatusCode, Json<StatusPageResource>)> {
        let mut settings = known(form).await?;
        settings.identity = settings.identity.at(&key)?;
        let saved = status_pages::put(&key, settings).await?;
        saved.log(Event::StatusPageCreated, Event::StatusPageUpdated).await?;

        Ok((
            saved.status(),
            Json(StatusPageResource::load(saved.into_inner()).await?),
        ))
    }
}

pub mod notification_channels {
    use laravel::prelude::*;

    use crate::actions::logs::Event;
    use crate::actions::notification_channels;
    use crate::http::handlers::api::notification_channels::{ChannelResource, settings};
    use crate::http::handlers::notification_channels::ChannelForm;
    use crate::models::NotificationChannel;

    pub async fn show(Params(key): Params<String>) -> laravel::Result<Json<ChannelResource>> {
        let record = NotificationChannel::find_or_fail(super::id_of::<NotificationChannel>(&key).await?).await?;

        Ok(Json(ChannelResource::new(record)))
    }

    pub async fn update(
        Params(key): Params<String>,
        Valid(form): Valid<ChannelForm>,
    ) -> laravel::Result<(StatusCode, Json<ChannelResource>)> {
        let mut settings = settings(form);
        settings.identity = settings.identity.at(&key)?;
        let saved = notification_channels::put(&key, settings).await?;
        saved.log(Event::ChannelCreated, Event::ChannelUpdated).await?;

        Ok((saved.status(), Json(ChannelResource::new(saved.into_inner()))))
    }
}

pub mod maintenance_windows {
    use laravel::prelude::*;

    use crate::actions::maintenance::Author;
    use crate::http::handlers::api::maintenance_windows::{self, MaintenanceWindowResource, save};
    use crate::http::handlers::maintenance_windows::MaintenanceWindowForm;
    use crate::models::{ApiKey, MaintenanceWindow};

    pub async fn find(key: &str) -> laravel::Result<MaintenanceWindow> {
        MaintenanceWindow::find_or_fail(super::id_of::<MaintenanceWindow>(key).await?).await
    }

    pub async fn show(
        api_key: Authenticated<ApiKey>,
        Params(key): Params<String>,
    ) -> laravel::Result<Json<MaintenanceWindowResource>> {
        maintenance_windows::show(api_key, find(&key).await?).await
    }

    pub async fn update(
        Authenticated(api_key): Authenticated<ApiKey>,
        Params(key): Params<String>,
        Valid(form): Valid<MaintenanceWindowForm>,
    ) -> laravel::Result<(StatusCode, Json<MaintenanceWindowResource>)> {
        save(form, Author::of(&api_key), Some(&key)).await
    }
}

pub mod maintenance_completions {
    use laravel::prelude::*;

    use super::maintenance_windows::find;
    use crate::http::handlers::api::maintenance_completions;
    use crate::models::ApiKey;

    pub async fn store(api_key: Authenticated<ApiKey>, Params(key): Params<String>) -> laravel::Result<Response> {
        maintenance_completions::store(api_key, find(&key).await?).await
    }
}

pub mod maintenance_renewals {
    use laravel::prelude::*;

    use super::maintenance_windows::find;
    use crate::http::handlers::api::maintenance_renewals::{self, RenewalForm};
    use crate::http::handlers::api::maintenance_windows::MaintenanceWindowResource;
    use crate::models::ApiKey;

    pub async fn store(
        api_key: Authenticated<ApiKey>,
        Params(key): Params<String>,
        form: Valid<RenewalForm>,
    ) -> laravel::Result<Json<MaintenanceWindowResource>> {
        maintenance_renewals::store(api_key, find(&key).await?, form).await
    }
}
