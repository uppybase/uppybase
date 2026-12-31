//! One document with something of every kind.

mod support;

use app::models::{MaintenanceWindow, Monitor, NotificationChannel, Service, StatusPage, Tag};
use laravel::testing::prelude::*;
use serde_json::Value;
use support::{Client, actions, document, ping};

/// How many records there are of every kind.
async fn counts() -> laravel::Result<[u64; 5]> {
    Ok([
        NotificationChannel::query().count().await?,
        Monitor::query().count().await?,
        Service::query().count().await?,
        StatusPage::query().count().await?,
        MaintenanceWindow::query().count().await?,
    ])
}

fn everything() -> Value {
    let mut web = ping("web");
    web["tags"] = json!(["customer"]);
    web["notification_channels"] = json!(["chat"]);

    document(json!({
        "defaults": { "monitors": { "group": "Example" }, "services": { "group": "Example" } },
        "notification_channels": [
            { "key": "chat", "name": "Chat", "kind": "slack", "webhook_url": "https://hooks.example.com/a", "backup_channel": "mail" },
            { "key": "mail", "name": "Mail", "kind": "email", "to": "ops@example.com" },
        ],
        "monitors": [web, ping("db")],
        "services": [
            { "key": "shop", "name": "Shop", "depends_on": [{ "key": "hosting" }], "roles": [{ "kind": "front_door", "monitors": [{ "key": "web" }] }] },
            { "key": "hosting", "name": "Hosting", "roles": [{ "kind": "database", "monitors": [{ "key": "db" }] }] },
        ],
        "status_pages": [
            { "key": "status", "name": "Status", "slug": "status", "published": true, "monitors": ["db"],
              "services": [{ "key": "shop", "roles": [{ "kind": "front_door" }] }] },
        ],
        "maintenance_windows": [
            { "key": "nightly", "title": "Nightly", "monitors": ["db"], "selector": { "tags": ["customer"], "services": ["shop"] },
              "recurrence": { "frequency": "daily", "start_time": "02:00", "duration_minutes": 30 } },
        ],
    }))
}

#[laravel::test]
async fn an_empty_server_gets_everything_and_loses_it_again(app: Application) -> laravel::Result<()> {
    let client = Client::new(&app).await?;
    let applied = client.settle(&everything()).await;
    assert_eq!(
        applied["summary"],
        json!({ "create": 8, "update": 0, "unchanged": 0, "prune": 0, "orphaned": 0 })
    );
    // The kinds come in the order of the document, and the keys by name...
    let expected = ["chat", "mail", "db", "web", "hosting", "shop", "status", "nightly"].map(|key| (key, "create"));
    assert_eq!(actions(&applied), expected);
    assert_eq!(counts().await?, [2, 2, 2, 1, 1]);
    app.get("/status/status").await.assert_ok().assert_see("Shop");

    // Doing it again writes nothing at all...
    let before = app::models::LogEntry::query().count().await?;
    app.travel(1.hour());
    let again = client.apply(&everything()).await;
    assert_eq!(
        (&again["changed"], &again["summary"]["unchanged"]),
        (&json!(false), &json!(8))
    );
    assert_eq!(app::models::LogEntry::query().count().await?, before);
    let written = Monitor::query()
        .filter(Monitor::updated_at.gt(laravel::now().minus(30.minutes())))
        .count()
        .await?;
    assert_eq!(written, 0);

    let nothing = |prune: &str| {
        let kinds = [
            "notification_channels",
            "monitors",
            "services",
            "status_pages",
            "maintenance_windows",
        ];
        let mut nothing = document(json!({ "options": { "prune": prune, "allow_empty": kinds } }));
        for kind in kinds {
            nothing[kind] = json!([]);
        }
        nothing
    };

    // A service cannot be switched off, but what it uses can...
    let applied = client.settle(&nothing("pause")).await;
    let expected = [
        ("chat", "disable"),
        ("mail", "disable"),
        ("db", "pause"),
        ("web", "pause"),
        ("hosting", "orphaned"),
        ("shop", "orphaned"),
        ("status", "unpublish"),
        ("nightly", "delete"),
    ];
    assert_eq!(actions(&applied), expected);

    // All of it comes back...
    let applied = client.settle(&everything()).await;
    assert_eq!(
        (&applied["summary"]["create"], &applied["summary"]["update"]),
        (&json!(1), &json!(5))
    );
    assert_eq!(Monitor::query().filter(Monitor::paused.eq(true)).count().await?, 0);

    let applied = client.settle(&nothing("delete")).await;
    assert_eq!(applied["summary"]["prune"], 8);
    assert_eq!(applied["warnings"], json!([]));
    assert_eq!(counts().await?, [0; 5]);
    // Labels are of everyone...
    assert_eq!(Tag::query().count().await?, 1);

    Ok(())
}

#[laravel::test]
async fn a_mistake_in_one_kind_undoes_all_of_them(app: Application) -> laravel::Result<()> {
    let client = Client::new(&app).await?;
    let mut wrong = everything();
    wrong["maintenance_windows"][0]["monitors"] = json!(["nothing"]);
    client.refused(422, "invalid_document", &wrong).await;
    assert_eq!(counts().await?, [0; 5]);

    Ok(())
}
