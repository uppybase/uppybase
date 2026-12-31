use laravel::auth::{Authenticate, RedirectIfAuthenticated};
use laravel::http::middleware::{PreventRequestForgery, Throttle};
use laravel::prelude::*;
use laravel::session::StartSession;

use crate::http::handlers::{
    accepted_invitations, alerting_settings, announcements, api_key_rotations, api_keys, api_reference,
    automation_activations, automation_publications, automation_rules, automation_runs, automation_test_runs,
    automation_version_restorations, automations, backup_bucket_tests, backup_downloads, backup_recovery_keys,
    backup_settings, backups, command_palette, dashboard, display_preferences, environments,
    group_offboarding_completions, group_offboardings, group_pauses, groups, heartbeat_schedules, incident_exports,
    incident_resolutions, incident_updates, incidents, invitation_resends, invitations, log_exports, logs,
    mail_messages, mail_settings, mail_settings_tests, mail_webhook_receipts, mail_webhooks, maintenance_completions,
    maintenance_extensions, maintenance_monitors, maintenance_previews, maintenance_windows, monitor_checks,
    monitor_exports, monitor_import_previews, monitor_imports, monitor_list_preferences, monitor_pauses,
    monitor_selection_channels, monitor_selection_environments, monitor_selection_groups, monitor_selection_intervals,
    monitor_selection_pauses, monitor_selection_tags, monitor_selections, monitors, notification_channel_tests,
    notification_channels, onboarding_dismissals, page_subscribers, password_reset_links, password_resets, passwords,
    profile, public_page_subscribers, public_status_pages, recovery_codes, security, server_move_arrivals,
    server_move_closures, server_move_copies, server_move_rehearsals, server_move_takeovers, server_moves,
    service_checks, service_incidents, service_mutes, service_pauses, services, sessions, settings, setup,
    setup_backups, setup_mail, setup_moves, shared_announcement_previews, shared_announcement_resolutions,
    shared_announcements, status_page_badges, status_page_feeds, status_page_monitor_badges, status_pages,
    subscription_cancellations, subscription_confirmations, subscriptions, tags, two_factor, two_factor_challenges,
    two_factor_confirmations, user_two_factor, users,
};
use crate::http::middleware::{identify_user, require_admin};

pub fn routes(route: &mut Router) {
    route.middleware(RedirectIfAuthenticated).group(|route| {
        route.get("/login", sessions::create);
        route.post("/login", sessions::store);
        route.get("/two-factor-challenge", two_factor_challenges::create);
        route.post("/two-factor-challenge", two_factor_challenges::store);
        route.get("/forgot-password", password_reset_links::create);
        route
            .post("/forgot-password", password_reset_links::store)
            .middleware(Throttle::per_minute(5).bucket("forgot-password"));
        route.get("/reset-password/{token}", password_resets::create);
        route.post("/reset-password", password_resets::store);
        route.get("/setup", setup::create);
        route.post("/setup", setup::store);
        // A pairing code is 256 random bits; this only keeps a stranger from making the server call around.
        route
            .post("/setup/move", setup_moves::store)
            .middleware(Throttle::per_minute(10).bucket("setup-move"));
        route.get("/join/{token}", accepted_invitations::create);
        route.post("/join/{token}", accepted_invitations::store);
    });

    route.middleware(Authenticate).middleware(identify_user).group(|route| {
        route.get("/", dashboard::show);
        route.get("/monitors", monitors::index);
        route.get("/monitors/{monitor}", monitors::show);
        route.get("/services", services::index);
        route.get("/services/{service}", services::show);
        route.get("/incidents", incidents::index);
        route.get("/groups/{monitor_group}", groups::show);
        route.get("/incidents/export", incident_exports::show);
        route.get("/incidents/{incident}", incidents::show);
        route.get("/maintenance", maintenance_windows::index);
        route.get(
            "/maintenance/{maintenance_window}/monitors",
            maintenance_monitors::index,
        );
        route.get("/settings", settings::show);
        route.get("/settings/profile", profile::edit);
        route.put("/settings/profile", profile::update);
        route.put("/settings/profile/display", display_preferences::update);
        route.put("/settings/profile/monitor-list", monitor_list_preferences::update);
        route.get("/settings/api-keys", api_keys::index);
        route.post("/settings/api-keys", api_keys::store);
        route.delete("/settings/api-keys/{api_key}", api_keys::destroy);
        route.post("/settings/api-keys/{api_key}/rotation", api_key_rotations::store);
        route.get("/settings/api-reference", api_reference::show);
        route.get("/settings/security", security::show);
        route.put("/settings/security/password", passwords::update);
        route.post("/settings/security/two-factor", two_factor::store);
        route.delete("/settings/security/two-factor", two_factor::destroy);
        route.post(
            "/settings/security/two-factor/confirmation",
            two_factor_confirmations::store,
        );
        route.post("/settings/security/recovery-codes", recovery_codes::store);
        // Not at the address of before, where a page still open from an older version expects another shape.
        route.get("/command-palette/results", command_palette::show);
        route.post("/logout", sessions::destroy);

        route.middleware(require_admin).group(admin_routes);
    });

    // The signature is the proof, so there is nobody to sign in.
    route
        .post("/webhooks/mail/{provider}", mail_webhook_receipts::store)
        .without_middleware::<StartSession>()
        .without_middleware::<PreventRequestForgery>();

    // Public pages are read-only, so they skip the session rather than store one for every visitor.
    route
        .get("/status/{status_page:slug}", public_status_pages::show)
        .without_middleware::<StartSession>()
        .without_middleware::<PreventRequestForgery>();
    route
        .get("/status/{status_page:slug}/badge.svg", status_page_badges::show)
        .without_middleware::<StartSession>()
        .without_middleware::<PreventRequestForgery>();
    route
        .get("/status/{status_page:slug}/feed.xml", status_page_feeds::show)
        .without_middleware::<StartSession>()
        .without_middleware::<PreventRequestForgery>();

    // Subscribing proves nothing about who asks, so it is only slowed down. The token in an email is the proof for
    // the rest, which mail programs also post to without ever having opened the page.
    route
        .post("/status/{status_page:slug}/subscribers", public_page_subscribers::store)
        .without_middleware::<StartSession>()
        .without_middleware::<PreventRequestForgery>()
        .middleware(Throttle::per_minute(5).bucket("page-subscribers"));
    route
        .get("/status/{status_page:slug}/subscription/{token}", subscriptions::show)
        .without_middleware::<StartSession>()
        .without_middleware::<PreventRequestForgery>();
    route
        .post(
            "/status/{status_page:slug}/subscription/{token}/confirmation",
            subscription_confirmations::store,
        )
        .without_middleware::<StartSession>()
        .without_middleware::<PreventRequestForgery>();
    // Opened as a link by mail programs that know no one-click unsubscribing, it shows the page with the button.
    route
        .get(
            "/status/{status_page:slug}/subscription/{token}/cancellation",
            subscriptions::show,
        )
        .without_middleware::<StartSession>()
        .without_middleware::<PreventRequestForgery>();
    route
        .post(
            "/status/{status_page:slug}/subscription/{token}/cancellation",
            subscription_cancellations::store,
        )
        .without_middleware::<StartSession>()
        .without_middleware::<PreventRequestForgery>();
    route
        .get(
            "/status/{status_page:slug}/monitors/{monitor}/badge.svg",
            status_page_monitor_badges::show,
        )
        .without_middleware::<StartSession>()
        .without_middleware::<PreventRequestForgery>();

    route.fallback(async || laravel::abort(404));
}

fn admin_routes(route: &mut Router) {
    route.get("/monitors/create", monitors::create);
    route.get("/heartbeat-schedules/preview", heartbeat_schedules::show);
    route.post("/monitors", monitors::store);
    route.get("/monitors/{monitor}/edit", monitors::edit);
    route.put("/monitors/{monitor}", monitors::update);
    route.delete("/monitors/{monitor}", monitors::destroy);
    route.post("/monitors/{monitor}/checks", monitor_checks::store);
    route.post("/monitors/{monitor}/pause", monitor_pauses::store);
    route.delete("/monitors/{monitor}/pause", monitor_pauses::destroy);
    route.post("/groups/{monitor_group}/pause", group_pauses::store);
    route.delete("/groups/{monitor_group}/pause", group_pauses::destroy);
    route.get("/groups/{monitor_group}/offboarding", group_offboardings::show);
    route.post("/groups/{monitor_group}/offboarding", group_offboardings::store);
    route.delete("/groups/{monitor_group}/offboarding", group_offboardings::destroy);
    route.post(
        "/groups/{monitor_group}/offboarding/completion",
        group_offboarding_completions::store,
    );
    route.get("/services/create", services::create);
    route.post("/services", services::store);
    route.get("/services/{service}/edit", services::edit);
    route.put("/services/{service}", services::update);
    route.delete("/services/{service}", services::destroy);
    route.post("/services/{service}/checks", service_checks::store);
    route.post("/services/{service}/pause", service_pauses::store);
    route.delete("/services/{service}/pause", service_pauses::destroy);
    route.post("/services/{service}/mute", service_mutes::store);
    route.delete("/services/{service}/mute", service_mutes::destroy);
    route.post("/services/{service}/incidents", service_incidents::store);
    route.post("/incidents/{incident}/resolution", incident_resolutions::store);
    route.post("/incidents/{incident}/updates", incident_updates::store);
    route.delete(
        "/incidents/{incident}/updates/{incident_message}",
        incident_updates::destroy,
    );
    route.delete("/monitor-selection", monitor_selections::destroy);
    route.post("/monitor-selection/pause", monitor_selection_pauses::store);
    route.delete("/monitor-selection/pause", monitor_selection_pauses::destroy);
    route.put("/monitor-selection/group", monitor_selection_groups::update);
    route.post("/monitor-selection/tags", monitor_selection_tags::store);
    route.delete("/monitor-selection/tags", monitor_selection_tags::destroy);
    route.put("/monitor-selection/environment", monitor_selection_environments::update);
    route.put("/monitor-selection/interval", monitor_selection_intervals::update);
    route.post("/monitor-selection/channels", monitor_selection_channels::store);
    route.put("/monitor-selection/channels", monitor_selection_channels::update);
    route.delete("/monitor-selection/channels", monitor_selection_channels::destroy);

    route.get("/logs", logs::index);
    route.get("/logs/export", log_exports::show);

    route.get("/notifications", notification_channels::index);
    route.get("/notifications/create", notification_channels::create);
    route.post("/notifications", notification_channels::store);
    route.get(
        "/notifications/{notification_channel}/edit",
        notification_channels::edit,
    );
    route.put("/notifications/{notification_channel}", notification_channels::update);
    route.delete("/notifications/{notification_channel}", notification_channels::destroy);
    route.post(
        "/notifications/{notification_channel}/test",
        notification_channel_tests::store,
    );

    route.get("/automations", automations::index);
    route.get("/automations/create", automations::create);
    route.post("/automations", automations::store);
    route.get("/automations/rules/create", automation_rules::create);
    route.post("/automations/rules", automation_rules::store);
    route.get("/automations/{flow}/edit", automations::edit);
    route.put("/automations/{flow}", automations::update);
    route.delete("/automations/{flow}", automations::destroy);
    route.post("/automations/{flow}/publication", automation_publications::store);
    route.post("/automations/{flow}/activation", automation_activations::store);
    route.delete("/automations/{flow}/activation", automation_activations::destroy);
    route.post("/automations/{flow}/test-runs", automation_test_runs::store);
    route.post(
        "/automations/{flow}/versions/{flow_version}/restoration",
        automation_version_restorations::store,
    );
    route.get("/automations/{flow}/runs", automation_runs::index);
    route.get("/automations/{flow}/runs/{flow_run}", automation_runs::show);
    route.get("/automations/{flow}/rule/edit", automation_rules::edit);
    route.put("/automations/{flow}/rule", automation_rules::update);

    route.get("/status-pages", status_pages::index);
    route.get("/status-pages/create", status_pages::create);
    route.post("/status-pages", status_pages::store);
    route.get("/status-pages/{status_page}/edit", status_pages::edit);
    route.put("/status-pages/{status_page}", status_pages::update);
    route.delete("/status-pages/{status_page}", status_pages::destroy);
    route.get("/status-pages/{status_page}/subscribers", page_subscribers::index);
    route.delete(
        "/status-pages/{status_page}/subscribers/{page_subscriber}",
        page_subscribers::destroy,
    );
    route.post("/status-pages/{status_page}/announcements", announcements::store);
    route.put(
        "/status-pages/{status_page}/announcements/{announcement}",
        announcements::update,
    );
    route.delete(
        "/status-pages/{status_page}/announcements/{announcement}",
        announcements::destroy,
    );

    route.get("/announcements", shared_announcements::index);
    route.get("/announcements/create", shared_announcements::create);
    route.post("/announcements", shared_announcements::store);
    route.post("/announcements/preview", shared_announcement_previews::store);
    route.get("/announcements/{shared_announcement}", shared_announcements::show);
    route.put("/announcements/{shared_announcement}", shared_announcements::update);
    route.delete("/announcements/{shared_announcement}", shared_announcements::destroy);
    route.post(
        "/announcements/{shared_announcement}/resolution",
        shared_announcement_resolutions::store,
    );
    route.delete(
        "/announcements/{shared_announcement}/resolution",
        shared_announcement_resolutions::destroy,
    );

    route.get("/maintenance/create", maintenance_windows::create);
    route.post("/maintenance", maintenance_windows::store);
    route.post("/maintenance/preview", maintenance_previews::store);
    route.get("/maintenance/{maintenance_window}/edit", maintenance_windows::edit);
    route.put("/maintenance/{maintenance_window}", maintenance_windows::update);
    route.delete("/maintenance/{maintenance_window}", maintenance_windows::destroy);
    route.post(
        "/maintenance/{maintenance_window}/completion",
        maintenance_completions::store,
    );
    route.post(
        "/maintenance/{maintenance_window}/extension",
        maintenance_extensions::store,
    );

    route.get("/settings/team", users::index);
    route.put("/settings/team/{user}", users::update);
    route.delete("/settings/team/{user}", users::destroy);
    route.delete("/settings/team/{user}/two-factor", user_two_factor::destroy);
    route.post("/settings/invitations", invitations::store);
    route.delete("/settings/invitations/{invitation}", invitations::destroy);
    route.post("/settings/invitations/{invitation}/resend", invitation_resends::store);

    route.get("/settings/groups", groups::index);
    route.post("/settings/groups", groups::store);
    route.put("/settings/groups/{monitor_group}", groups::update);
    route.delete("/settings/groups/{monitor_group}", groups::destroy);

    route.get("/settings/tags", tags::index);
    route.post("/settings/tags", tags::store);
    route.put("/settings/tags/{tag}", tags::update);
    route.delete("/settings/tags/{tag}", tags::destroy);

    route.get("/alerting/limits", alerting_settings::edit);
    route.put("/alerting/limits", alerting_settings::update);
    // Emails sent before the limits left Settings still link here.
    route.permanent_redirect("/settings/alerting", "/alerting/limits");
    route.get("/settings/import", monitor_imports::create);
    route.post("/settings/import", monitor_imports::store);
    route.post("/settings/import/preview", monitor_import_previews::store);
    route.get("/settings/export", monitor_exports::show);

    route.get("/settings/mail", mail_settings::edit);
    route.put("/settings/mail", mail_settings::update);
    route.delete("/settings/mail", mail_settings::destroy);
    route.post("/settings/mail/test", mail_settings_tests::store);
    route.put("/settings/mail/webhooks/{provider}", mail_webhooks::update);
    route.delete("/settings/mail/webhooks/{provider}", mail_webhooks::destroy);
    route.get("/settings/mail-log", mail_messages::index);

    route.get("/settings/environments", environments::index);
    route.put("/settings/environments/{monitor_environment}", environments::update);
    route.delete("/settings/environments/{monitor_environment}", environments::destroy);

    route.get("/setup/mail", setup_mail::edit);
    route.put("/setup/mail", setup_mail::update);
    route.get("/setup/backups", setup_backups::edit);
    route.put("/setup/backups", setup_backups::update);
    route.post("/onboarding/dismissal", onboarding_dismissals::store);

    route.get("/settings/backups", backups::index);
    route.post("/settings/backups", backups::store);
    route.put("/settings/backups/settings", backup_settings::update);
    route.post("/settings/backups/bucket-test", backup_bucket_tests::store);
    // The key is behind the password, so guesses at it are slowed down like guesses at the login.
    route
        .post("/settings/backups/recovery-key", backup_recovery_keys::store)
        .middleware(Throttle::per_minute(5).bucket("recovery-key"));
    route.get("/settings/backups/{backup}/download", backup_downloads::show);

    route.get("/settings/move", server_moves::show);
    // The code opens the whole database to whoever holds it, so it is slowed down like the recovery key.
    route
        .post("/settings/move", server_moves::store)
        .middleware(Throttle::per_minute(5).bucket("move-code"));
    route.delete("/settings/move", server_moves::destroy);
    route.post("/settings/move/copy", server_move_copies::store);
    route.post("/settings/move/takeover", server_move_takeovers::store);
    route
        .post("/settings/move/arrivals", server_move_arrivals::store)
        .middleware(Throttle::per_minute(12).bucket("move-arrivals"));
    route.post("/settings/move/closure", server_move_closures::store);
    route
        .post("/settings/move/rehearsal", server_move_rehearsals::store)
        .middleware(Throttle::per_minute(6).bucket("move-rehearsal"));
}
