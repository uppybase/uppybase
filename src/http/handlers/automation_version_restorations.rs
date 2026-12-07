use laravel::prelude::*;

use crate::actions::logs::{self, Event};
use crate::automations::flows;
use crate::http::handlers::automations::ensure_in_use;
use crate::http::toast;
use crate::models::{Flow, FlowVersion, User};

/// Puts an earlier published version back as the draft, to look over and publish again.
pub async fn store(
    Authenticated(user): Authenticated<User>,
    flow: Flow,
    flow_version: FlowVersion,
) -> laravel::Result<Redirect> {
    ensure_in_use(&flow)?;

    if flow_version.flow_id != flow.id || flow_version.published_at.is_none() {
        return Err(laravel::abort(404));
    }

    flows::restore(&flow, &flow_version, Some(user.id)).await?;

    logs::record(Event::AutomationRestored)
        .on(&flow)
        .with("version", flow_version.number)
        .await?;
    toast::success("automation_restored", &flow.name)?;

    Ok(Redirect::back())
}
