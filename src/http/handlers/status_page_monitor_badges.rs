use laravel::prelude::*;
use laravel::str::Uuid;

use crate::actions::badges::Badge;
use crate::actions::maintenance;
use crate::http::handlers::status_page_badges::{BadgeQuery, image};
use crate::models::{Monitor, StatusPage};

pub async fn show(
    status_page: StatusPage,
    Params((_, monitor_id)): Params<(String, Uuid)>,
    Query(query): Query<BadgeQuery>,
) -> laravel::Result<Response> {
    if !status_page.published {
        return Err(laravel::abort(404));
    }

    // Only monitors the page shows have a badge, so the address of one reveals nothing the page doesn't...
    let monitor = status_page
        .monitors()
        .query()
        .filter(Monitor::id.eq(monitor_id))
        .first_or_fail()
        .await?;
    let is_under_maintenance = maintenance::is_over(monitor.id).await?;
    let status = monitor.display_status(is_under_maintenance);

    Ok(image(&Badge::for_monitor(query.label.unwrap_or(monitor.name), status)))
}
