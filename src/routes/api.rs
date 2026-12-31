use laravel::auth::Authenticate;
use laravel::http::middleware::{LimitBody, Throttle, Timeout};
use laravel::prelude::*;
use serde_json::json;

use crate::http::guards::ApiKeys;
use crate::http::handlers::api::{
    announcements, applies, apply_previews, backups, by_key, check_results, configurations, environments, groups,
    incident_resolutions, incident_updates, incidents, maintenance_completions, maintenance_extensions,
    maintenance_previews, maintenance_renewals, maintenance_windows, monitor_incidents, monitor_pauses, monitor_uptime,
    monitors, notification_channel_tests, notification_channels, openapi, service_incidents, service_mutes,
    service_pauses, services, status_pages, tags,
};
use crate::http::handlers::{
    heartbeat_exits, heartbeat_failures, heartbeat_starts, heartbeats, move_link, takeover_progress,
};
use crate::http::middleware::{
    identify_api_key, refuse_maintenance_keys, require_maintenance_access, require_write_access, throttle_api_key,
};

pub fn routes(route: &mut Router) {
    route.get("/version", async || {
        Json(json!({ "uppybase": env!("CARGO_PKG_VERSION"), "laravel": laravel::VERSION }))
    });

    // Cron jobs and shell scripts usually end in a bare `curl <url>`, which is a GET.
    route.get("/push/{token}", heartbeats::store);
    route.post("/push/{token}", heartbeats::store);
    route.get("/push/{token}/start", heartbeat_starts::store);
    route.post("/push/{token}/start", heartbeat_starts::store);
    route.get("/push/{token}/fail", heartbeat_failures::store);
    route.post("/push/{token}/fail", heartbeat_failures::store);
    route.get("/push/{token}/{exit_code}", heartbeat_exits::store);
    route.post("/push/{token}/{exit_code}", heartbeat_exits::store);
    route.get("/v1/openapi.json", openapi::show);

    route.get("/move/progress", takeover_progress::show);
    // As often as heartbeats come in, so not held to the limit of the routes below.
    route.post("/move/heartbeat", move_link::heartbeat::store);

    // Signed with the pairing code of a move, which is all the proof these ask for.
    route
        .prefix("/move")
        .middleware(Throttle::per_minute(30).bucket("move"))
        .group(|route| {
            route.post("/manifest", move_link::manifest::store);
            route.post("/key", move_link::key::store);
            route.post("/secrets", move_link::secrets::store);
            route.post("/dump", move_link::dump::store);
            route.post("/reach", move_link::reach::store);
            route.post("/handover", move_link::handover::store);
            route.post("/completion", move_link::completion::store);
            route.post("/cancellation", move_link::cancellation::store);
            route.post("/arrival", move_link::arrival::store);
            route.post("/closure", move_link::closure::store);
        });
    route.fallback(async || laravel::abort(404));

    route
        .prefix("/v1")
        .middleware(Authenticate::via::<ApiKeys>())
        .middleware(identify_api_key)
        .middleware(throttle_api_key)
        .middleware(refuse_maintenance_keys)
        .group(|route| {
            route.get("/monitors", monitors::index);
            route.get("/monitors/by-key/{key}", by_key::monitors::show);
            route.get("/monitors/{monitor}", monitors::show);
            route.get("/monitors/{monitor}/results", check_results::index);
            route.get("/monitors/{monitor}/incidents", monitor_incidents::index);
            route.get("/monitors/{monitor}/uptime", monitor_uptime::show);
            route.get("/services", services::index);
            route.get("/services/by-key/{key}", by_key::services::show);
            route.get("/services/{service}", services::show);
            route.get("/tags", tags::index);
            route.get("/tags/{tag}", tags::show);
            route.get("/groups", groups::index);
            route.get("/groups/{monitor_group}", groups::show);
            route.get("/environments", environments::index);
            route.get("/environments/{monitor_environment}", environments::show);
            route.get("/incidents", incidents::index);
            route.get("/incidents/{incident}", incidents::show);
            route.get("/incidents/{incident}/updates", incident_updates::index);
            route.get("/status-pages", status_pages::index);
            route.get("/status-pages/by-key/{key}", by_key::status_pages::show);
            route.get("/status-pages/{status_page}", status_pages::show);
            route.get("/status-pages/{status_page}/announcements", announcements::index);
            route.get(
                "/status-pages/{status_page}/announcements/{announcement}",
                announcements::show,
            );
            route.get("/notification-channels", notification_channels::index);
            route.get(
                "/notification-channels/by-key/{key}",
                by_key::notification_channels::show,
            );
            route.get(
                "/notification-channels/{notification_channel}",
                notification_channels::show,
            );
            route.get("/maintenance-windows", maintenance_windows::index);
            route.get("/configuration", configurations::show);
            route
                .post("/apply/preview", apply_previews::store)
                .middleware(LimitBody::megabytes(10))
                .middleware(Timeout::after(2.minutes()));

            // All that a key that may only do maintenance can reach. Of the windows it sees only those it made...
            route.without_middleware::<refuse_maintenance_keys>().group(|route| {
                route.get("/maintenance-windows/by-key/{key}", by_key::maintenance_windows::show);
                route.get("/maintenance-windows/{maintenance_window}", maintenance_windows::show);

                route.middleware(require_maintenance_access).group(|route| {
                    route.post("/maintenance-windows", maintenance_windows::store);
                    route.post("/maintenance-windows/preview", maintenance_previews::store);
                    route.put("/maintenance-windows/by-key/{key}", by_key::maintenance_windows::update);
                    route.post(
                        "/maintenance-windows/by-key/{key}/completion",
                        by_key::maintenance_completions::store,
                    );
                    route.post(
                        "/maintenance-windows/by-key/{key}/renewal",
                        by_key::maintenance_renewals::store,
                    );
                    route.post(
                        "/maintenance-windows/{maintenance_window}/completion",
                        maintenance_completions::store,
                    );
                    route.post(
                        "/maintenance-windows/{maintenance_window}/renewal",
                        maintenance_renewals::store,
                    );
                });
            });

            // Backups hold every secret in the database, so listing them needs write access too...
            route.middleware(require_write_access).group(|route| {
                route.get("/backups", backups::index);
                route.post("/backups", backups::store);
                route
                    .post("/apply", applies::store)
                    .middleware(LimitBody::megabytes(10))
                    .middleware(Timeout::after(2.minutes()));
                route.post("/monitors", monitors::store);
                route.put("/monitors/by-key/{key}", by_key::monitors::update);
                route.put("/monitors/{monitor}", monitors::update);
                route.patch("/monitors/{monitor}", monitors::patch);
                route.delete("/monitors/{monitor}", monitors::destroy);
                route.post("/monitors/{monitor}/pause", monitor_pauses::store);
                route.delete("/monitors/{monitor}/pause", monitor_pauses::destroy);
                route.post("/services", services::store);
                route.put("/services/by-key/{key}", by_key::services::update);
                route.put("/services/{service}", services::update);
                route.delete("/services/{service}", services::destroy);
                route.post("/services/{service}/pause", service_pauses::store);
                route.delete("/services/{service}/pause", service_pauses::destroy);
                route.post("/services/{service}/mute", service_mutes::store);
                route.delete("/services/{service}/mute", service_mutes::destroy);
                route.post("/services/{service}/incidents", service_incidents::store);
                route.post("/tags", tags::store);
                route.put("/tags/{tag}", tags::update);
                route.delete("/tags/{tag}", tags::destroy);
                route.post("/groups", groups::store);
                route.put("/groups/{monitor_group}", groups::update);
                route.delete("/groups/{monitor_group}", groups::destroy);
                route.post("/environments", environments::store);
                route.put("/environments/{monitor_environment}", environments::update);
                route.delete("/environments/{monitor_environment}", environments::destroy);
                route.post("/incidents/{incident}/resolution", incident_resolutions::store);
                route.post("/incidents/{incident}/updates", incident_updates::store);
                route.delete(
                    "/incidents/{incident}/updates/{incident_message}",
                    incident_updates::destroy,
                );
                route.post("/status-pages", status_pages::store);
                route.put("/status-pages/by-key/{key}", by_key::status_pages::update);
                route.put("/status-pages/{status_page}", status_pages::update);
                route.delete("/status-pages/{status_page}", status_pages::destroy);
                route.post("/status-pages/{status_page}/announcements", announcements::store);
                route.put(
                    "/status-pages/{status_page}/announcements/{announcement}",
                    announcements::update,
                );
                route.delete(
                    "/status-pages/{status_page}/announcements/{announcement}",
                    announcements::destroy,
                );
                route.post("/notification-channels", notification_channels::store);
                route.put(
                    "/notification-channels/by-key/{key}",
                    by_key::notification_channels::update,
                );
                route.put(
                    "/notification-channels/{notification_channel}",
                    notification_channels::update,
                );
                route.delete(
                    "/notification-channels/{notification_channel}",
                    notification_channels::destroy,
                );
                route.post(
                    "/notification-channels/{notification_channel}/test",
                    notification_channel_tests::store,
                );
                route.put("/maintenance-windows/{maintenance_window}", maintenance_windows::update);
                route.delete(
                    "/maintenance-windows/{maintenance_window}",
                    maintenance_windows::destroy,
                );
                route.post(
                    "/maintenance-windows/{maintenance_window}/extension",
                    maintenance_extensions::store,
                );
            });
        });
}
