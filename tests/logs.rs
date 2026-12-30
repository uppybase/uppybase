use app::actions::logs::{self, Event};
use app::actions::probes::Outcome;
use app::actions::{monitors, retention};
use app::models::{ActorKind, ApiAccess, ApiKey, LogEntry, LogLevel, Monitor, User};
use laravel::model::create;
use laravel::testing::prelude::*;

async fn entries() -> laravel::Result<Vec<LogEntry>> {
    LogEntry::query()
        .order_by(LogEntry::created_at.asc())
        .order_by(LogEntry::id.asc())
        .get()
        .await
}

#[laravel::test]
async fn only_admins_can_open_the_log(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let viewer = User::factory().viewer().create().await?;

    app.get("/logs").await.assert_redirect_to("/login");
    app.get("/logs").acting_as(&viewer).await.assert_forbidden();
    app.get("/logs")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .component("logs/Index")
        .has_count("entries.data", 0);

    Ok(())
}

#[laravel::test]
async fn an_action_is_logged_with_who_did_it_and_what_it_was_about(app: Application) -> laravel::Result<()> {
    let admin = create!(User::factory() { name: "Dylan" }).await?;
    let monitor = create!(Monitor::factory() { name: "Website" }).await?;

    app.post(format!("/monitors/{}/pause", monitor.id))
        .acting_as(&admin)
        .from("/")
        .await
        .assert_redirect_to("/");

    app.assert_database_has(
        "log_entries",
        json!({
            "event": "monitor.paused",
            "category": "change",
            "level": "info",
            "actor_kind": "user",
            "actor_id": admin.id,
            "actor_name": "Dylan",
            "subject_kind": "monitor",
            "subject_id": monitor.id,
            "subject_name": "Website",
            "ip": null,
        }),
    )
    .await;

    Ok(())
}

#[laravel::test]
async fn a_change_through_the_api_is_logged_under_its_key(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let monitor = Monitor::factory().create().await?;
    let token = ApiKey::generate_token();
    let key = create!(ApiKey {
        user: &admin,
        name: "deploy",
        token_hash: ApiKey::hash(&token),
        token_prefix: ApiKey::prefix(&token),
        access: ApiAccess::Write,
    })
    .await?;

    app.post(format!("/api/v1/monitors/{}/pause", monitor.id))
        .token(&token)
        .await
        .assert_ok();
    app.get("/api/v1/monitors").token(&token).await.assert_ok();

    let entries = entries().await?;
    assert_eq!(entries.len(), 1, "reading through the API is not logged");
    assert_eq!(entries[0].event, "monitor.paused");
    assert_eq!(entries[0].actor_kind, ActorKind::ApiKey);
    assert_eq!(entries[0].actor_id, Some(key.id));
    assert_eq!(entries[0].actor_name.as_deref(), Some("deploy"));

    Ok(())
}

#[laravel::test]
async fn going_down_and_recovering_are_logged_but_passing_checks_are_not(_app: Application) -> laravel::Result<()> {
    let monitor = create!(Monitor::factory() { name: "Website", retries: 0 }).await?;

    let monitor = monitors::record(monitor, Outcome::up(Some(80), None)).await?;
    let monitor = monitors::record(monitor, Outcome::down("Timed out")).await?;
    let monitor = monitors::record(monitor, Outcome::down("Timed out")).await?;
    let monitor = monitors::record(monitor, Outcome::up(Some(90), None)).await?;
    monitors::record(monitor, Outcome::up(Some(85), None)).await?;

    let entries = entries().await?;
    let events: Vec<&str> = entries.iter().map(|entry| entry.event.as_str()).collect();
    assert_eq!(events, ["monitor.down", "monitor.recovered"]);
    assert_eq!(entries[0].actor_kind, ActorKind::System);
    assert_eq!(entries[0].level, LogLevel::Error);
    assert_eq!(entries[0].subject_name.as_deref(), Some("Website"));
    assert_eq!(entries[0].context["cause"], "Timed out");

    Ok(())
}

#[laravel::test]
async fn what_the_app_does_itself_is_not_blamed_on_whoever_made_the_request(_app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let monitor = Monitor::factory().create().await?;
    logs::Actor::user(&admin, "203.0.113.5".parse()?).remember();

    logs::record(Event::MonitorPaused).on(&monitor).await?;
    logs::record(Event::MonitorDown).by_system().on(&monitor).await?;

    let entries = entries().await?;
    assert_eq!(entries[0].actor_kind, ActorKind::User);
    assert_eq!(entries[1].actor_kind, ActorKind::System);
    assert_eq!(entries[1].actor_id, None);

    Ok(())
}

#[laravel::test]
async fn details_that_run_long_are_cut_down_to_the_short_facts(_app: Application) -> laravel::Result<()> {
    let names = vec!["n".repeat(255); 20];

    logs::record(Event::AlertFailed)
        .with("error", "e".repeat(3_000))
        .await?;
    logs::record(Event::MonitorsDeleted)
        .with("count", 20)
        .with("names", &names)
        .await?;

    let entries = entries().await?;
    assert_eq!(
        entries[0].context["error"].as_str().map(|text| text.chars().count()),
        Some(1_001)
    );
    assert_eq!(entries[1].context, json!({ "count": 20, "truncated": true }));

    Ok(())
}

#[laravel::test]
async fn sign_ins_are_logged_with_the_address_they_came_from(app: Application) -> laravel::Result<()> {
    let user = create!(User::factory() { name: "Dylan", password: "password" }).await?;

    app.post("/login")
        .form([("email", user.email.as_str()), ("password", "wrong")])
        .await
        .assert_invalid(&["email"]);
    app.post("/login")
        .form([("email", user.email.as_str()), ("password", "password")])
        .await
        .assert_redirect_to("/");

    let entries = entries().await?;
    let events: Vec<&str> = entries.iter().map(|entry| entry.event.as_str()).collect();
    assert_eq!(events, ["auth.sign_in_failed", "auth.signed_in"]);
    assert_eq!(entries[0].actor_kind, ActorKind::Unknown);
    assert_eq!(entries[0].subject_id, Some(user.id));
    assert_eq!(entries[1].actor_id, Some(user.id));
    assert!(entries.iter().all(|entry| entry.ip.is_some()));

    Ok(())
}

#[laravel::test]
async fn a_failed_sign_in_for_nobodys_address_does_not_keep_what_was_typed(app: Application) -> laravel::Result<()> {
    User::factory().create().await?;

    app.post("/login")
        .form([("email", "hunter2@example.com"), ("password", "wrong")])
        .await
        .assert_invalid(&["email"]);

    let entries = entries().await?;
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].subject_name, None);
    assert!(!serde_json::to_string(&entries[0])?.contains("hunter2"));

    Ok(())
}

#[laravel::test]
async fn deleting_a_selection_is_one_entry_that_outlives_the_monitors(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let first = create!(Monitor::factory() { name: "Website" }).await?;
    let second = create!(Monitor::factory() { name: "API" }).await?;

    app.delete("/monitor-selection")
        .acting_as(&admin)
        .from("/")
        .json(json!({ "selection": { "monitor_ids": [first.id, second.id] } }))
        .await
        .assert_redirect_to("/");

    let entries = entries().await?;
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].event, "monitors.deleted");
    assert_eq!(entries[0].context["count"], 2);
    assert_eq!(entries[0].context["names"].as_array().map(Vec::len), Some(2));

    Ok(())
}

#[laravel::test]
async fn pausing_a_selection_says_which_monitors_it_was(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let website = create!(Monitor::factory() { name: "Website" }).await?;
    let api = create!(Monitor::factory() { name: "API", paused: true }).await?;

    app.post("/monitor-selection/pause")
        .acting_as(&admin)
        .from("/")
        .json(json!({ "selection": { "monitor_ids": [website.id, api.id] } }))
        .await
        .assert_redirect_to("/");
    app.delete("/monitor-selection/pause")
        .acting_as(&admin)
        .from("/")
        .json(json!({ "selection": { "monitor_ids": [website.id] } }))
        .await
        .assert_redirect_to("/");

    let entries = entries().await?;
    assert_eq!(entries[0].event, "monitors.paused");
    assert_eq!(entries[0].context["names"].as_array().map(Vec::len), Some(2));
    assert_eq!(entries[1].event, "monitors.resumed");
    assert_eq!(entries[1].context["names"], json!(["Website"]));

    Ok(())
}

#[laravel::test]
async fn a_channel_change_is_logged_without_its_secret(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;

    app.post("/notifications")
        .acting_as(&admin)
        .json(json!({
            "name": "Ops",
            "kind": "slack",
            "webhook_url": "https://hooks.slack.com/services/T000/B000/secret",
            "enabled": true,
        }))
        .await
        .assert_redirect_to("/notifications");

    let entries = entries().await?;
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].event, "channel.created");
    assert_eq!(entries[0].subject_name.as_deref(), Some("Ops"));
    assert!(!serde_json::to_string(&entries[0])?.contains("hooks.slack.com"));

    Ok(())
}

#[laravel::test]
async fn the_log_lists_newest_first_and_can_be_narrowed(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let present = laravel::now();
    let admin = create!(User::factory() { name: "Dylan" }).await?;
    let website = create!(Monitor::factory() { name: "Website" }).await?;
    let api = create!(Monitor::factory() { name: "API" }).await?;
    logs::Actor::user(&admin, "203.0.113.5".parse()?).remember();

    app.travel_to(present.minus(3.days()));
    logs::record(Event::MonitorDown).by_system().on(&website).await?;
    app.travel_to(present.minus(2.days()));
    logs::record(Event::MonitorPaused).on(&api).await?;
    app.travel_to(present.minus(1.hour()));
    logs::record(Event::SignedIn).await?;
    app.travel_to(present);
    api.clone().delete().await?;

    app.get("/logs")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .has_count("entries.data", 3)
        .equals("entries.data.0.event", "auth.signed_in")
        .equals("entries.data.2.event", "monitor.down")
        // The deleted monitor keeps its name on the entry but can no longer be opened.
        .equals("entries.data.1.subject_name", "API")
        .has_count("existing", 1)
        .equals("existing.0", website.id.to_string());

    for (query, event) in [
        ("tab=check", "monitor.down"),
        ("tab=team", "auth.signed_in"),
        ("level=error", "monitor.down"),
        ("search=api", "monitor.paused"),
        ("period=24h", "auth.signed_in"),
        ("actor=system", "monitor.down"),
        ("actor=user&tab=team", "auth.signed_in"),
    ] {
        app.get(format!("/logs?{query}"))
            .acting_as(&admin)
            .await
            .assert_inertia()
            .has_count("entries.data", 1)
            .equals("entries.data.0.event", event);
    }

    Ok(())
}

#[laravel::test]
async fn the_log_can_be_narrowed_to_one_subject(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let website = create!(Monitor::factory() { name: "Website" }).await?;
    let api = create!(Monitor::factory() { name: "API" }).await?;
    logs::record(Event::MonitorPaused).on(&website).await?;
    logs::record(Event::MonitorPaused).on(&api).await?;
    logs::record(Event::MonitorResumed).on(&api).await?;

    app.get(format!("/logs?subject={}", api.id))
        .acting_as(&admin)
        .await
        .assert_inertia()
        .has_count("entries.data", 2)
        .equals("subject.name", "API");

    Ok(())
}

#[laravel::test]
async fn a_monitor_shows_its_own_activity_to_admins_only(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let viewer = User::factory().viewer().create().await?;
    let website = create!(Monitor::factory() { name: "Website" }).await?;
    let api = create!(Monitor::factory() { name: "API" }).await?;
    logs::record(Event::MonitorPaused).on(&website).await?;
    logs::record(Event::MonitorDown).by_system().on(&api).await?;

    app.get(format!("/monitors/{}", website.id))
        .acting_as(&admin)
        .await
        .assert_inertia()
        .has_count("activity", 1)
        .equals("activity.0.event", "monitor.paused");
    app.get(format!("/monitors/{}", website.id))
        .acting_as(&viewer)
        .await
        .assert_inertia()
        .equals("activity", json!(null));

    Ok(())
}

#[laravel::test]
async fn the_log_downloads_as_a_file_with_the_filters_of_the_page(app: Application) -> laravel::Result<()> {
    let admin = create!(User::factory() { name: "Dylan" }).await?;
    let viewer = User::factory().viewer().create().await?;
    let website = create!(Monitor::factory() { name: "Website, main" }).await?;
    let formula = create!(Monitor::factory() { name: "=HYPERLINK(1)" }).await?;
    logs::record(Event::MonitorDown).by_system().on(&website).await?;
    logs::record(Event::MonitorPaused).on(&formula).await?;

    app.get("/logs/export").acting_as(&viewer).await.assert_forbidden();

    app.get("/logs/export?format=csv")
        .acting_as(&admin)
        .await
        .assert_ok()
        .assert_header_contains("content-type", "text/csv")
        .assert_header_contains("content-disposition", "attachment; filename=\"uppybase-log-")
        .assert_see("time,level,category,event,actor_kind,actor,subject_kind,subject,ip,details")
        // A comma is quoted, and a name that starts like a formula cannot run in a spreadsheet.
        .assert_see(",monitor.down,system,,monitor,\"Website, main\",")
        .assert_see(",monitor.paused,system,,monitor,'=HYPERLINK(1),");

    app.get("/logs/export?format=ndjson&level=error")
        .acting_as(&admin)
        .await
        .assert_ok()
        .assert_header_contains("content-type", "application/x-ndjson")
        .assert_see("\"event\":\"monitor.down\"")
        .assert_dont_see("monitor.paused");

    // Taking the log along is itself worth an entry, and it is not part of its own file.
    app.assert_database_has(
        "log_entries",
        json!({ "event": "log.downloaded", "actor_name": "Dylan", "category": "system" }),
    )
    .await;

    Ok(())
}

#[laravel::test]
async fn entries_about_checks_are_pruned_sooner_than_who_did_what(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let present = laravel::now();
    let monitor = Monitor::factory().create().await?;

    for days_ago in [100, 40, 5] {
        app.travel_to(present.minus(days_ago.days()));
        logs::record(Event::MonitorDown).on(&monitor).await?;
        logs::record(Event::MonitorPaused).on(&monitor).await?;
    }
    app.travel_to(present);

    retention::prune().await?;

    let entries = entries().await?;
    let kept = |event: &str| entries.iter().filter(|entry| entry.event == event).count();
    assert_eq!(kept("monitor.down"), 1, "only the check entry of 5 days ago is left");
    assert_eq!(kept("monitor.paused"), 2, "the change of 40 days ago is still kept");

    Ok(())
}

#[test]
fn every_event_has_a_sentence_and_a_key_of_its_own() {
    let locale: serde_json::Value =
        serde_json::from_str(include_str!("../resources/js/locales/en.json")).expect("the locale file is JSON");
    let mut keys = std::collections::HashSet::new();

    for event in Event::ALL {
        let sentence = event
            .key()
            .split('.')
            .fold(&locale["logs"]["events"], |node, part| &node[part]);

        assert!(
            sentence.is_string(),
            "`{}` has no sentence under logs.events",
            event.key()
        );
        assert!(keys.insert(event.key()), "`{}` is used by two events", event.key());
    }
}
