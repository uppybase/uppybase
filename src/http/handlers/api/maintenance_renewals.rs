use laravel::prelude::*;

use crate::actions::identity::Saved;
use crate::actions::logs::{self, Event};
use crate::actions::maintenance::{self, Author};
use crate::http::handlers::api::maintenance_windows::{MaintenanceWindowResource, ensure_theirs};
use crate::models::{ApiKey, MaintenanceWindow};

#[laravel::input]
#[validate(authenticated)]
pub struct RenewalForm {
    #[validate(required, between(1, 1440))]
    minutes: i32,
}

/// Has one-off work in progress go on for at least so many minutes from now.
pub async fn store(
    Authenticated(key): Authenticated<ApiKey>,
    maintenance_window: MaintenanceWindow,
    Valid(form): Valid<RenewalForm>,
) -> laravel::Result<Json<MaintenanceWindowResource>> {
    ensure_theirs(Author::of(&key), &maintenance_window)?;

    let saved = maintenance::renew(maintenance_window, form.minutes).await?;

    if let Saved::Updated(window, _) = &saved {
        logs::record(Event::MaintenanceExtended).on(window).await?;
    }

    Ok(Json(MaintenanceWindowResource::load(saved.into_inner()).await?))
}
