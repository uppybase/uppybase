use laravel::prelude::*;
use laravel::validation::invalid;

use crate::actions::logs::{self, Event};
use crate::automations::flows;
use crate::http::handlers::automations::ensure_in_use;
use crate::http::toast;
use crate::models::{Flow, User};

pub async fn store(Authenticated(user): Authenticated<User>, mut flow: Flow) -> laravel::Result<Redirect> {
    ensure_in_use(&flow)?;

    if flow.published_version_id.is_none() {
        invalid!(enabled => "Publish this automation before turning it on.");
    }

    flows::enable(&mut flow, true, Some(user.id)).await?;

    logs::record(Event::AutomationEnabled).on(&flow).await?;
    toast::success("automation_enabled", &flow.name)?;

    Ok(Redirect::back())
}

/// Turns the automation off, which also stops the runs it has under way.
pub async fn destroy(Authenticated(user): Authenticated<User>, mut flow: Flow) -> laravel::Result<Redirect> {
    ensure_in_use(&flow)?;

    flows::enable(&mut flow, false, Some(user.id)).await?;

    logs::record(Event::AutomationDisabled).on(&flow).await?;
    toast::warning("automation_disabled", &flow.name)?;

    Ok(Redirect::back())
}
