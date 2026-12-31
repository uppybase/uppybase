//! What is stored, told as a document that can be applied.

mod support;

use std::collections::BTreeSet;

use app::models::{
    ApiAccess, Impact, MaintenanceWindow, ManagedBy, Monitor, NotificationChannel, PageServiceRole, RoleKind, Service,
    ServiceRole, StatusPage, Tag,
};
use laravel::model::{create, update};
use laravel::testing::prelude::*;
use serde_json::Value;
use support::{Client, document, key_with, ping};

const OURS: &str = "/api/v1/configuration?tool=uppy&scope=production";
const UNMANAGED: &str = "/api/v1/configuration?unmanaged=true";

async fn export(client: &Client<'_>, path: &str) -> Value {
    client.app.get(path).token(&client.read).await.assert_ok().json()
}

/// The code and the key of every note.
fn notes(export: &Value) -> Vec<(&str, &str)> {
    let notes = export["notes"].as_array().unwrap();

    notes
        .iter()
        .map(|note| (note["code"].as_str().unwrap(), note["key"].as_str().unwrap()))
        .collect()
}

fn channels() -> Value {
    let hook = "https://hooks.example.com/services/a-secret";
    let kinds = json!([
        { "kind": "email", "to": "ops@example.com", "backup_channel": "slack", "rate_limit": null, "retry_attempts": 1 },
        { "kind": "slack", "webhook_url": hook, "rate_limit": { "count": 5, "window_seconds": 120 } },
        { "kind": "discord", "webhook_url": hook, "enabled": false },
        { "kind": "telegram", "bot_token": "123:abc", "chat_id": "-100" },
        { "kind": "teams", "webhook_url": hook },
        { "kind": "ntfy", "url": "https://ann:secret@ntfy.example.com", "topic": "alerts", "access_token": "tk_secret" },
        { "kind": "pagerduty", "routing_key": "0123456789abcdef0123456789abcdef" },
        { "kind": "webhook", "url": hook },
        { "kind": "gotify", "url": "https://gotify.example.com", "access_token": "token" },
        { "kind": "mattermost", "webhook_url": hook },
        { "kind": "google_chat", "webhook_url": "https://chat.googleapis.com/v1/spaces/a/messages?key=b&token=c" },
        { "kind": "pushover", "access_token": "a".repeat(30), "user_key": "u".repeat(30), "device": "phone", "emergency": true },
        { "kind": "matrix", "homeserver": "https://matrix.example.com", "room_id": "!abc:example.com", "access_token": "token" },
        { "kind": "apprise", "url": "https://apprise.example.com", "config_key": "secret", "tags": "ops", "username": "ann", "password": "secret" },
        { "kind": "ntfy", "key": "plain-ntfy", "topic": "plain" },
        { "kind": "apprise", "key": "plain-apprise", "url": "https://apprise.example.com", "config_key": "secret" },
    ]);

    named(kinds, |item| item["kind"].as_str().unwrap().to_owned())
}

fn monitors() -> Value {
    let probes = [
        json!({ "type": "http", "url": "https://example.com" }),
        json!({
            "type": "http", "url": "https://example.com/health", "method": "POST", "body": "{\"a\": 1}",
            "headers": [{ "name": "X-Key", "value": "secret" }, { "name": "x-key", "value": "another" }],
            "auth": { "type": "basic", "username": "ann", "password": "secret" }, "accepted_statuses": ["200-299", "401"],
            "ignore_tls_errors": true, "max_redirects": 0, "keyword": "ok", "keyword_absent": true,
            "json": { "path": "$.status", "operator": "greater_than", "value": "3" },
        }),
        json!({ "type": "http", "url": "https://example.com", "auth": { "type": "bearer", "token": "secret" }, "json": { "path": "a", "value": "" } }),
        json!({ "type": "http", "url": "https://example.com", "auth": { "type": "basic", "username": "ann" } }),
        json!({ "type": "tcp", "host": "db.example.com", "port": 5432 }),
        json!({ "type": "ping", "host": "example.com" }),
        json!({ "type": "dns", "hostname": "example.com", "record_type": "MX", "expected": "mail" }),
        json!({ "type": "dns", "hostname": "example.com", "record_type": "A" }),
        json!({ "type": "certificate", "host": "example.com", "port": 443, "min_days_remaining": 14 }),
        json!({ "type": "domain", "domain": "example.com", "min_days_remaining": 30 }),
        json!({ "type": "push" }),
        json!({ "type": "push", "schedule": { "expression": "0 3 * * *", "timezone": "Europe/London" }, "grace_seconds": 600, "max_run_seconds": 3600 }),
    ];
    let mut monitors: Vec<Value> = probes
        .into_iter()
        .enumerate()
        .map(|(index, probe)| json!({ "key": format!("m{index}"), "name": format!("Monitor {index}"), "probe": probe }))
        .collect();
    let settings = [
        json!({ "retries": 2, "retry_interval_seconds": null, "notification_channels": ["email", "slack"] }),
        json!({ "retries": 0, "paused": true, "alert_all_channels": false }),
        json!({ "retries": 5, "retry_interval_seconds": 15, "tags": ["Customer", "web"], "group": "Example" }),
        json!({ "retry_interval_seconds": 60, "environment": "Production", "inverted": true }),
        json!({ "interval_seconds": 300, "timeout_seconds": 5, "reminder_minutes": 30, "degraded_after_ms": 500, "certificate_warning_days": 7 }),
    ];
    // The last one is a push monitor, whose defaults are others...
    for (index, settings) in settings.into_iter().enumerate().chain([(
        11,
        json!({ "retries": 1, "retry_interval_seconds": 30, "interval_seconds": 604_800 }),
    )]) {
        for (field, value) in settings.as_object().unwrap() {
            monitors[index][field] = value.clone();
        }
    }

    json!(monitors)
}

fn services() -> Value {
    json!([
        { "key": "shop", "name": "Shop", "group": "Example", "muted": true, "depends_on": [{ "key": "hosting" }, { "key": "mail", "impact": "supporting" }],
          "roles": [
            { "kind": "front_door", "monitors": [{ "key": "m0", "primary": true }] },
            { "kind": "database", "monitors": [{ "key": "m1" }, { "key": "m2" }, { "key": "m3" }] },
            { "kind": "database", "impact": "supporting", "monitors": [{ "key": "m4" }] },
            { "kind": "cache", "name": "Sessions", "impact": "critical", "requirement": "custom", "min_up": 1, "external": true, "monitors": [{ "key": "m4" }, { "key": "m5" }] },
        ] },
        { "key": "hosting", "name": "Hosting", "roles": [{ "kind": "other", "monitors": [{ "key": "m6" }] }] },
        { "key": "mail", "name": "Mail", "roles": [{ "kind": "queue", "monitors": [{ "key": "m7" }, { "key": "m8" }] }] },
    ])
}

fn pages() -> Value {
    json!([
        { "key": "public", "name": "Status", "slug": "status", "description": "Ours", "monitors": ["m9", "m0"], "custom_domain": "status.example.com",
          "logo_url": "https://example.com/logo.png", "theme": "light", "footer_text": "Example", "outage_mails_enabled": true, "published": true,
          "services": [
            { "key": "shop", "public_name": "Store", "roles": [{ "kind": "database", "public_name": "Data" }, { "kind": "cache", "name": "Sessions" }] },
            { "key": "hosting" },
        ] },
        { "key": "internal", "name": "Internal", "slug": "internal" },
    ])
}

fn windows() -> Value {
    json!([
        { "key": "once", "title": "Moving", "description": "To a new server", "starts_at": "2199-01-01T00:00:00.123456Z", "ends_at": "2199-01-01T02:00:00Z", "monitors": ["m1", "m0"] },
        { "key": "daily", "title": "Backups", "all_monitors": true, "recurrence": { "frequency": "daily", "start_time": "02:30", "duration_minutes": 30 } },
        { "key": "weekly", "title": "Weekly", "selector": { "tags": ["Customer"], "groups": ["Example"], "services": ["shop", "mail"] },
          "recurrence": { "frequency": "weekly", "weekdays": ["sunday", "monday"], "start_time": "23:30", "duration_minutes": 60, "timezone": "Europe/London", "until": "2199-01-01" } },
        { "key": "monthly", "title": "Monthly", "monitors": ["m2"], "selector": { "environments": ["Production"] },
          "recurrence": { "frequency": "monthly", "day_of_month": 31, "start_time": "00:00", "duration_minutes": 1440, "timezone": "America/New_York" } },
    ])
}

fn named(mut items: Value, name: impl Fn(&Value) -> String) -> Value {
    for item in items.as_array_mut().unwrap() {
        let name = name(item);
        item["name"] = json!(name);
        if item["key"].is_null() {
            item["key"] = json!(name);
        }
    }

    items
}

fn everything() -> Value {
    document(json!({
        "notification_channels": channels(),
        "monitors": monitors(),
        "services": services(),
        "status_pages": pages(),
        "maintenance_windows": windows(),
    }))
}

fn item<'a>(export: &'a Value, list: &str, key: &str) -> &'a Value {
    let items = export["document"][list].as_array().unwrap();

    items.iter().find(|item| item["key"] == key).unwrap()
}

#[laravel::test]
async fn what_is_exported_changes_nothing_when_it_is_sent_back(app: Application) -> laravel::Result<()> {
    let client = Client::new(&app).await?;
    client.settle(&everything()).await;

    let exported = export(&client, OURS).await;
    let sent_back = client.preview(&exported["document"]).await;
    assert_eq!(
        (&sent_back["changed"], &sent_back["items"]),
        (&json!(false), &json!([]))
    );
    let applied = client.apply(&exported["document"]).await;
    assert_eq!(applied["changed"], false);
    assert_eq!(applied["summary"]["unchanged"], 16 + 12 + 3 + 2 + 4);

    // Only what differs from the default is there...
    assert_eq!(
        item(&exported, "monitors", "m5"),
        &json!({ "key": "m5", "name": "Monitor 5", "probe": { "type": "ping", "host": "example.com" } })
    );
    assert_eq!(item(&exported, "monitors", "m0")["retry_interval_seconds"], Value::Null);
    assert!(
        item(&exported, "monitors", "m0")
            .as_object()
            .unwrap()
            .contains_key("retry_interval_seconds")
    );
    assert_eq!(item(&exported, "monitors", "m1")["paused"], true);
    assert_eq!(
        item(&exported, "monitors", "m1")["probe"]["headers"],
        json!([{ "name": "X-Key" }, { "name": "x-key" }])
    );
    assert_eq!(item(&exported, "services", "shop"), &services()[0]);
    assert_eq!(
        item(&exported, "status_pages", "internal"),
        &json!({ "key": "internal", "name": "Internal", "slug": "internal", "published": false })
    );
    assert_eq!(item(&exported, "maintenance_windows", "daily"), &windows()[1]);
    assert_eq!(
        item(&exported, "notification_channels", "plain-ntfy"),
        &json!({ "key": "plain-ntfy", "name": "ntfy", "kind": "ntfy", "topic": "plain" })
    );

    assert_eq!(item(&exported, "status_pages", "public"), &pages()[0]);

    // Nothing secret is, but it is told...
    let text = exported.to_string();
    for secret in ["a-secret", "123:abc", "tk_secret", "ann:secret", "uuuuuu", "another"] {
        assert!(!text.contains(secret), "{secret}");
    }
    let of_m1: Vec<&Value> = exported["notes"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|note| note["key"] == "m1")
        .collect();
    assert_eq!(of_m1.len(), 3);
    assert_eq!(
        of_m1[0],
        &json!({
            "kind": "monitor", "key": "m1", "code": "secret_left_out",
            "message": "probe.headers[0].value is a secret that nobody can read back. Left out, the stored one is kept.",
        })
    );
    assert!(notes(&exported).iter().all(|(code, _)| *code == "secret_left_out"));

    Ok(())
}

#[laravel::test]
async fn taking_over_what_is_exported_gives_it_a_key_and_nothing_more(app: Application) -> laravel::Result<()> {
    let client = Client::new(&app).await?;
    client.apply(&everything()).await;
    let nobody = None::<ManagedBy>;
    let none = None::<String>;
    update!(NotificationChannel::query() { key: none.clone(), managed_by: nobody.clone() }).await?;
    update!(Monitor::query() { key: none.clone(), managed_by: nobody.clone() }).await?;
    update!(Service::query() { key: none.clone(), managed_by: nobody.clone() }).await?;
    update!(StatusPage::query() { key: none.clone(), managed_by: nobody.clone() }).await?;
    update!(MaintenanceWindow::query() { key: none, managed_by: nobody }).await?;

    let exported = export(&client, UNMANAGED).await;
    let mut taking_over = exported["document"].clone();
    assert_eq!(taking_over["managed_by"], Value::Null);
    taking_over["managed_by"] = json!({ "tool": "uppy" });
    taking_over["options"] = json!({ "adopt": "unmanaged" });
    let applied = client.settle(&taking_over).await;
    let items = applied["items"].as_array().unwrap();
    assert_eq!(items.len(), 37);
    for item in items {
        let changes = item["changes"].as_array().unwrap();
        let fields: Vec<&Value> = changes.iter().map(|change| &change["field"]).collect();
        assert_eq!(
            (&item["action"], fields),
            (&json!("update"), vec![&json!("key"), &json!("managed_by")]),
            "{item}"
        );
    }

    // Keys come from the names, and two of the same name get their own...
    let keys = |list: &str| -> BTreeSet<String> {
        let items = exported["document"][list].as_array().unwrap();

        items
            .iter()
            .map(|item| item["key"].as_str().unwrap().to_owned())
            .collect()
    };
    assert!(keys("notification_channels").contains("google-chat"));
    assert!(keys("notification_channels").is_superset(&["ntfy".to_owned(), "ntfy-2".to_owned()].into()));
    assert_eq!(keys("services"), ["hosting", "mail", "shop"].map(str::to_owned).into());
    assert!(exported["document"]["monitors"][0]["adopt_id"].is_string());

    Ok(())
}

#[laravel::test]
async fn an_export_says_what_a_document_cannot(app: Application) -> laravel::Result<()> {
    let client = Client::new(&app).await?;
    client.apply(&everything()).await;
    update!(NotificationChannel::query().filter(NotificationChannel::name.eq("email")) {
        key: None::<String>,
        managed_by: None::<ManagedBy>,
    })
    .await?;
    update!(Monitor::query().filter(Monitor::key.eq("m9")) { paused: true, pruned_at: laravel::now() }).await?;
    Tag::query().filter(Tag::name.eq("Customer")).delete().await?;
    Monitor::query().filter(Monitor::key.eq("m6")).delete().await?;

    let exported = export(&client, OURS).await;
    let told: Vec<(&str, &str)> = notes(&exported)
        .into_iter()
        .filter(|(code, _)| *code != "secret_left_out")
        .collect();
    assert_eq!(
        told,
        [
            ("pruned", "m9"),
            ("no_key", "m0"),
            ("incomplete", "hosting"),
            ("incomplete", "weekly")
        ]
    );
    assert_eq!(
        item(&exported, "monitors", "m0")["notification_channels"],
        json!(["slack"])
    );
    assert_eq!(item(&exported, "services", "hosting")["roles"], json!([]));

    // A selector with less in it would cover more, so this is not accepted...
    assert_eq!(
        item(&exported, "maintenance_windows", "weekly")["selector"]["tags"],
        json!(["Customer"])
    );
    client.refused(422, "invalid_document", &exported["document"]).await;

    // Only the names of the roles tell them apart...
    let shop = Service::query().filter(Service::key.eq("shop")).first_or_fail().await?;
    let second = shop
        .roles()
        .filter(ServiceRole::kind.eq(RoleKind::Database) & ServiceRole::impact.eq(Impact::Supporting))
        .first_or_fail()
        .await?;
    update!(PageServiceRole::query().filter(PageServiceRole::public_name.eq("Data")) { service_role_id: second.id })
        .await?;
    let exported = export(&client, &format!("{OURS}&kinds=status_pages")).await;
    assert_eq!(notes(&exported), [("ambiguous_role", "public")]);

    Ok(())
}

#[laravel::test]
async fn a_role_that_lost_a_monitor_is_exported_with_what_it_can_still_ask(app: Application) -> laravel::Result<()> {
    let client = Client::new(&app).await?;
    let mut all = everything();
    all["services"][0]["roles"][3]["min_up"] = json!(2);
    client.apply(&all).await;
    Monitor::query().filter(Monitor::key.eq("m5")).delete().await?;

    let exported = export(&client, OURS).await;
    assert!(notes(&exported).contains(&("incomplete", "shop")));
    assert_eq!(item(&exported, "services", "shop")["roles"][3]["min_up"], 1);
    client.settle(&exported["document"]).await;

    Ok(())
}

#[laravel::test]
async fn a_monitor_that_is_left_out_is_not_referred_to_by_a_key_it_does_not_have(
    app: Application,
) -> laravel::Result<()> {
    let client = Client::new(&app).await?;
    client.apply(&everything()).await;
    let nobody = None::<ManagedBy>;
    let none = None::<String>;
    update!(Monitor::query().filter(Monitor::key.eq("m6")) {
        key: none.clone(),
        managed_by: nobody.clone(),
        paused: true,
        pruned_at: laravel::now(),
    })
    .await?;
    update!(Service::query().filter(Service::key.eq("hosting")) { key: none, managed_by: nobody }).await?;

    let exported = export(&client, UNMANAGED).await;
    assert!(notes(&exported).contains(&("no_key", "hosting")));
    assert_eq!(item(&exported, "services", "hosting")["roles"], json!([]));

    Ok(())
}

#[laravel::test]
async fn an_export_is_about_what_was_asked(app: Application) -> laravel::Result<()> {
    let client = Client::new(&app).await?;
    client.apply(&everything()).await;
    let mut other = document(json!({ "monitors": [ping("other")] }));
    other["managed_by"] = json!({ "tool": "uppy" });
    client.apply(&other).await;
    let mine = create!(Monitor::factory() { name: "Søren's *shop*" }).await?;
    create!(Monitor::factory() { name: "***" }).await?;
    create!(MaintenanceWindow::factory() { title: "Long ago", ends_at: laravel::now().minus(1.minute()) }).await?;
    // The key of work that is over is still taken...
    create!(MaintenanceWindow::factory() { title: "Old", key: "plan", ends_at: laravel::now().minus(1.minute()) })
        .await?;
    create!(MaintenanceWindow::factory().covering_all() { title: "Plan" }).await?;

    let lists = |export: &Value| -> Vec<String> { export["document"].as_object().unwrap().keys().cloned().collect() };
    let without_scope = export(&client, "/api/v1/configuration?tool=uppy").await;
    assert_eq!(without_scope["document"], {
        let mut expected = other.clone();
        expected["monitors"][0] = ping("other");
        expected
    });

    let some = export(&client, &format!("{OURS}&kinds=services,monitors")).await;
    assert_eq!(lists(&some), ["version", "managed_by", "monitors", "services"]);
    assert_eq!(client.apply(&some["document"]).await["changed"], false);

    let unmanaged = export(&client, UNMANAGED).await;
    assert_eq!(lists(&unmanaged), ["version", "monitors", "maintenance_windows"]);
    let keys: Vec<&Value> = unmanaged["document"]["monitors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|it| &it["key"])
        .collect();
    assert_eq!(keys, ["monitor", "s-ren-s-shop"]);
    assert_eq!(item(&unmanaged, "monitors", "s-ren-s-shop")["adopt_id"], json!(mine.id));
    assert_eq!(
        unmanaged["document"]["maintenance_windows"].as_array().unwrap().len(),
        1
    );
    assert_eq!(unmanaged["document"]["maintenance_windows"][0]["key"], "plan-2");

    for wrong in [
        "",
        "?tool=uppy&unmanaged=true",
        "?scope=production",
        "?scope=a&unmanaged=true",
        "?tool=",
        "?tool=uppy&kinds=tags",
        "?tool=uppy&kinds=",
    ] {
        let answer = app
            .get(format!("/api/v1/configuration{wrong}"))
            .token(&client.read)
            .await;
        answer.assert_status(422);
    }
    app.get(OURS).await.assert_status(401);
    let maintenance = key_with(ApiAccess::Maintenance).await?;
    app.get(OURS).token(&maintenance).await.assert_status(403);

    Ok(())
}
