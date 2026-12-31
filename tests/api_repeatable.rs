//! What a script or a tool such as Terraform counts on: sending the same thing again finds the same record and leaves
//! it alone.

use app::models::{
    ApiKey, LogEntry, MaintenanceWindow, Monitor, MonitorEnvironment, MonitorGroup, NotificationChannel, Service,
    StatusPage, Tag, TagColor, User,
};
use laravel::model::{create, update};
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use laravel::time::{Timestamp, ToSpan};
use serde_json::Value;

const UNKNOWN: &str = "01a23667-f4a3-79b4-9c4d-36eaba60ccf6";

struct Api<'a> {
    app: &'a Application,
    token: String,
}

impl<'a> Api<'a> {
    async fn new(app: &'a Application) -> laravel::Result<Self> {
        let user = User::factory().create().await?;
        let token = ApiKey::generate_token();
        create!(ApiKey {
            user: &user,
            name: "CI",
            token_hash: ApiKey::hash(&token),
            token_prefix: ApiKey::prefix(&token),
        })
        .await?;

        Ok(Self { app, token })
    }

    async fn get(&self, path: &str) -> TestResponse {
        self.app.get(format!("/api/v1/{path}")).token(&self.token).await
    }

    async fn post(&self, path: &str, body: &Value) -> TestResponse {
        self.app
            .post(format!("/api/v1/{path}"))
            .token(&self.token)
            .json(body)
            .await
    }

    async fn put(&self, path: &str, body: &Value) -> TestResponse {
        self.app
            .put(format!("/api/v1/{path}"))
            .token(&self.token)
            .json(body)
            .await
    }

    async fn patch(&self, path: &str, body: &Value) -> TestResponse {
        self.app
            .patch(format!("/api/v1/{path}"))
            .token(&self.token)
            .json(body)
            .await
    }

    async fn ids(&self, path: &str) -> Vec<String> {
        self.get(path)
            .await
            .assert_ok()
            .json()
            .as_array()
            .unwrap()
            .iter()
            .map(|record| record["id"].as_str().unwrap().to_string())
            .collect()
    }
}

async fn events() -> laravel::Result<Vec<String>> {
    LogEntry::query()
        .order_by(LogEntry::id.asc())
        .pluck(LogEntry::event)
        .await
}

fn website(name: &str) -> Value {
    json!({ "name": name, "probe": { "type": "http", "url": "https://shop.example.com" } })
}

/// One of every resource that can have a key, with what creates it.
async fn resources() -> laravel::Result<Vec<(&'static str, Value)>> {
    let monitor = Monitor::factory().create().await?;

    Ok(vec![
        (
            "monitors",
            json!({
                "name": "Shop",
                "probe": { "type": "http", "url": "https://shop.example.com" },
                "tags": [{ "name": "client", "color": "pink" }],
                "group": "Webshops",
                "environment": "Production",
                "paused": false,
            }),
        ),
        (
            "services",
            json!({ "name": "Shop", "group": "Webshops", "muted": false, "roles": [
                { "kind": "frontend", "monitors": [{ "id": monitor.id, "primary": true }] },
            ] }),
        ),
        (
            "status-pages",
            json!({ "name": "Shop", "slug": "shop", "monitor_ids": [monitor.id] }),
        ),
        (
            "notification-channels",
            json!({ "name": "Ops", "kind": "ntfy", "topic": "ops", "access_token": "tk_secret" }),
        ),
        (
            "maintenance-windows",
            json!({
                "title": "Patch night",
                "recurrence": { "frequency": "daily", "start_time": "02:00", "duration_minutes": 60 },
                "monitor_ids": [monitor.id],
            }),
        ),
    ])
}

#[laravel::test]
async fn a_key_makes_the_same_request_safe_to_repeat(app: Application) -> laravel::Result<()> {
    let api = Api::new(&app).await?;

    for (resource, body) in resources().await? {
        // These look like the parts of other addresses, and must still be read as keys...
        for key in ["shop.production:1", "results", "by-key"] {
            let mut body = body.clone();
            if key != "shop.production:1" {
                match resource {
                    "services" => continue,
                    "status-pages" => body["slug"] = json!(format!("shop-{key}")),
                    _ => {}
                }
            }
            let url = format!("{resource}/by-key/{key}");

            api.get(&url).await.assert_not_found();
            let created = api
                .put(&url, &body)
                .await
                .assert_created()
                .assert_json_path("key", key)
                .json();
            let logged = events().await?.len();

            let again = api.put(&url, &body).await.assert_ok().json();
            assert_eq!(again, created, "{resource}");
            assert_eq!(events().await?.len(), logged, "{resource}");
            assert_eq!(api.get(&url).await.assert_ok().json(), created);
            assert_eq!(api.ids(&format!("{resource}?key={key}")).await.len(), 1);
        }
    }

    Ok(())
}

#[laravel::test]
async fn a_key_that_is_taken_is_answered_with_what_has_it(app: Application) -> laravel::Result<()> {
    let api = Api::new(&app).await?;

    for (resource, body) in resources().await? {
        let mut body = body;
        body["key"] = json!("shop");
        let first = api.post(resource, &body).await.assert_created().json();

        if resource == "services" {
            let other = Monitor::factory().create().await?;
            body["roles"][0]["monitors"] = json!([{ "id": other.id }]);
        }
        let name = if resource == "maintenance-windows" {
            "title"
        } else {
            "name"
        };
        body[name] = json!("Another");
        body["slug"] = json!("another");
        api.post(resource, &body)
            .await
            .assert_status(409)
            .assert_exact_json(json!({ "message": "The key shop is already in use.", "id": first["id"] }));

        body["key"] = json!("another");
        let second = api.post(resource, &body).await.assert_created().json();
        body["key"] = json!("shop");
        let second_url = format!("{resource}/{}", second["id"].as_str().unwrap());
        api.put(&second_url, &body)
            .await
            .assert_status(409)
            .assert_json_path("id", first["id"].clone());

        // Left out the key stays, and sent as null it goes...
        body.as_object_mut().unwrap().remove("key");
        api.put(&second_url, &body)
            .await
            .assert_ok()
            .assert_json_path("key", "another");
        body["key"] = json!(null);
        api.put(&second_url, &body)
            .await
            .assert_ok()
            .assert_json_path("key", json!(null));
    }

    Ok(())
}

#[laravel::test]
async fn unusable_keys_are_refused(app: Application) -> laravel::Result<()> {
    let api = Api::new(&app).await?;

    for key in ["-shop", "shop one", "shop/one", "café", &"a".repeat(129)] {
        let mut body = website("Shop");
        body["key"] = json!(key);
        api.post("monitors", &body).await.assert_invalid(&["key"]);
    }

    let mut body = website("Shop");
    api.put("monitors/by-key/-shop", &body).await.assert_invalid(&["key"]);

    // A key in the body is another one, so the request would make a new monitor each time...
    for key in [json!("other"), json!(null)] {
        body["key"] = key;
        api.put("monitors/by-key/shop", &body).await.assert_invalid(&["key"]);
    }
    app.assert_database_count("monitors", 0).await;

    // Keys tell upper case from lower...
    body["key"] = json!("shop");
    api.put("monitors/by-key/shop", &body).await.assert_created();
    api.get("monitors/by-key/SHOP").await.assert_not_found();

    Ok(())
}

#[laravel::test]
async fn the_log_names_the_fields_that_changed_and_never_their_values(app: Application) -> laravel::Result<()> {
    let api = Api::new(&app).await?;
    let changes = [
        (
            "monitors",
            "monitor.updated",
            json!({
                "interval_seconds": 300,
                "probe": {
                    "type": "http",
                    "url": "https://shop.example.com?token=hidden",
                    "headers": [{ "name": "X-Token", "value": "hidden" }],
                },
                "tags": [],
            }),
            json!(["interval_seconds", "headers", "url", "tags"]),
        ),
        (
            "services",
            "service.updated",
            json!({ "name": "hidden", "group": null }),
            json!(["name", "group"]),
        ),
        (
            "status-pages",
            "status_page.updated",
            json!({ "footer_text": "hidden", "monitor_ids": [] }),
            json!(["footer_text", "monitors"]),
        ),
        (
            "notification-channels",
            "channel.updated",
            json!({ "kind": "ntfy", "topic": "ops", "access_token": "tk_hidden", "enabled": false }),
            json!(["enabled", "access_token"]),
        ),
    ];
    let resources = resources().await?;

    for (resource, event, change, fields) in changes {
        let (_, body) = resources.iter().find(|(name, _)| *name == resource).unwrap();
        let record = api.post(resource, body).await.assert_created().json();
        let url = format!("{resource}/{}", record["id"].as_str().unwrap());

        let mut body = body.clone();
        for (field, value) in change.as_object().unwrap() {
            body[field] = value.clone();
        }

        for _ in 0..2 {
            api.put(&url, &body).await.assert_ok();
        }

        let logged = LogEntry::query().filter(LogEntry::event.eq(event)).get().await?;
        assert_eq!(logged.len(), 1, "{resource}: the second time changed nothing");
        assert_eq!(sorted(&logged[0].context["fields"]), sorted(&fields), "{resource}");
        assert!(!logged[0].context.to_string().contains("hidden"), "{resource}");
    }

    Ok(())
}

fn sorted(names: &Value) -> Vec<&str> {
    let mut names: Vec<&str> = names.as_array().unwrap().iter().filter_map(Value::as_str).collect();
    names.sort();

    names
}

#[laravel::test]
async fn a_tool_finds_what_it_keeps(app: Application) -> laravel::Result<()> {
    let api = Api::new(&app).await?;

    for (resource, body) in resources().await? {
        let mut body = body;
        body["managed_by"] = json!({ "tool": "ansible", "scope": "shops/eu" });
        let record = api
            .post(resource, &body)
            .await
            .assert_created()
            .assert_json_path("managed_by", json!({ "tool": "ansible", "scope": "shops/eu" }))
            .json();
        let id = record["id"].as_str().unwrap().to_string();

        for (filter, found) in [
            ("ansible", true),
            ("ansible/shops/eu", true),
            ("ansible/shops", false),
            ("terraform", false),
        ] {
            let ids = api.ids(&format!("{resource}?managed_by={filter}")).await;
            assert_eq!(ids.contains(&id), found, "{resource} {filter}");
        }

        // An empty filter is a variable somebody forgot to fill in...
        api.get(&format!("{resource}?managed_by="))
            .await
            .assert_invalid(&["managed_by"]);
        api.get(&format!("{resource}?key=")).await.assert_invalid(&["key"]);

        body.as_object_mut().unwrap().remove("managed_by");
        let url = format!("{resource}/{id}");
        api.put(&url, &body)
            .await
            .assert_ok()
            .assert_json_path("managed_by.tool", "ansible");
        body["managed_by"] = json!(null);
        api.put(&url, &body)
            .await
            .assert_ok()
            .assert_json_path("managed_by", json!(null));
        body["managed_by"] = json!({ "tool": "a tool" });
        api.put(&url, &body).await.assert_invalid(&["managed_by.tool"]);
    }

    Ok(())
}

#[laravel::test]
async fn monitors_are_found_by_name_tag_group_and_environment(app: Application) -> laravel::Result<()> {
    let api = Api::new(&app).await?;
    // Names that differ only in case can both be there from before...
    let lower = create!(Tag {
        name: "client",
        color: TagColor::Pink
    })
    .await?;
    let upper = create!(Tag {
        name: "Client",
        color: TagColor::Pink
    })
    .await?;
    let group = create!(MonitorGroup { name: "Webshops" }).await?;
    let environment = create!(MonitorEnvironment::factory() { name: "Acceptance" }).await?;
    let one = create!(Monitor::factory() { name: "One", group_id: Some(group.id) }).await?;
    let two = create!(Monitor::factory() { name: "Two", environment_id: Some(environment.id) }).await?;
    one.tags().attach(&lower).await?;
    two.tags().attach(&upper).await?;
    Monitor::factory().create().await?;

    let (one, two) = (one.id.to_string(), two.id.to_string());
    assert_eq!(api.ids("monitors").await.len(), 3);
    assert_eq!(api.ids("monitors?name=One").await, [one.as_str()]);
    assert_eq!(api.ids("monitors?tag=CLIENT").await, [one.as_str(), two.as_str()]);
    assert_eq!(api.ids("monitors?tag=client&group=webshops").await, [one.as_str()]);
    assert_eq!(api.ids("monitors?environment=acceptance").await, [two.as_str()]);
    assert!(api.ids("monitors?tag=nobody-uses-this").await.is_empty());
    assert!(api.ids("monitors?group=nobody-uses-this").await.is_empty());
    api.get("monitors?tag=").await.assert_invalid(&["tag"]);

    // Someone who writes the name as it is written gets that tag, not its double...
    let mut body = website("Three");
    body["tags"] = json!([{ "name": "Client" }]);
    api.post("monitors", &body)
        .await
        .assert_created()
        .assert_json_path("tags.0.id", upper.id);

    Ok(())
}

#[laravel::test]
async fn only_what_is_checked_and_when_moves_the_next_check(app: Application) -> laravel::Result<()> {
    let api = Api::new(&app).await?;
    let id = api.post("monitors", &website("Shop")).await.json()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let url = format!("monitors/{id}");
    let later = laravel::now().plus(5.minutes()).timestamp();
    let next_check = async || Ok::<Timestamp, laravel::Error>(Monitor::query().first_or_fail().await?.next_check_at);
    let mut monitor = Monitor::query().first_or_fail().await?;
    update!(monitor { next_check_at: later }).await?;
    let later = next_check().await?;

    let mut body = website("Webshop");
    body["tags"] = json!([{ "name": "client" }]);
    body["retries"] = json!(5);
    api.put(&url, &body)
        .await
        .assert_ok()
        .assert_json_path("name", "Webshop");
    assert_eq!(next_check().await?, later);
    assert_eq!(events().await?, ["monitor.created", "monitor.updated"]);

    // A tag alone is a change too, but not one to the checks...
    body["tags"] = json!([]);
    api.put(&url, &body).await.assert_ok();
    assert_eq!(next_check().await?, later);
    assert_eq!(events().await?.len(), 3);

    body["interval_seconds"] = json!(300);
    api.put(&url, &body).await.assert_ok();
    assert!(next_check().await? < later);

    Ok(())
}

#[laravel::test]
async fn saving_a_push_monitor_again_does_not_hide_that_it_never_reports(app: Application) -> laravel::Result<()> {
    let api = Api::new(&app).await?;
    let admin = User::query().first_or_fail().await?;
    let mut body = json!({
        "name": "Backup",
        "probe": { "type": "push", "grace_seconds": 600 },
        "interval_seconds": 3600,
    });
    let created = api.post("monitors", &body).await.assert_created().json();
    let url = format!("monitors/{}", created["id"].as_str().unwrap());
    let before = Monitor::query().first_or_fail().await?;

    app.travel(30.minutes());
    api.put(&url, &body).await.assert_ok();
    body["name"] = json!("Nightly backup");
    api.put(&url, &body).await.assert_ok();
    app.put(format!("/monitors/{}", before.id))
        .acting_as(&admin)
        .json(json!({
            "name": "Backup of the night",
            "kind": "push",
            "interval_seconds": 3600,
            "timeout_seconds": 10,
            "retries": 0,
            "grace_seconds": 600,
            "alert_after": 1,
        }))
        .await
        .assert_redirect();
    let renamed = Monitor::query().first_or_fail().await?;
    assert_eq!(renamed.name, "Backup of the night");
    assert_eq!(renamed.expected_at, before.expected_at);
    assert_eq!(renamed.next_check_at, before.next_check_at);

    // More grace moves the deadline, not the moment the job was due...
    body["probe"]["grace_seconds"] = json!(1200);
    api.put(&url, &body).await.assert_ok();
    let patient = Monitor::query().first_or_fail().await?;
    assert_eq!(patient.expected_at, before.expected_at);
    assert_eq!(patient.next_check_at, before.next_check_at + 10.minutes());

    body["interval_seconds"] = json!(7200);
    api.put(&url, &body).await.assert_ok();
    assert!(Monitor::query().first_or_fail().await?.expected_at > before.expected_at);

    Ok(())
}

#[laravel::test]
async fn a_monitor_is_paused_and_resumed_with_its_other_settings(app: Application) -> laravel::Result<()> {
    let api = Api::new(&app).await?;
    let mut body = website("Shop");
    body["paused"] = json!(true);
    let created = api
        .post("monitors", &body)
        .await
        .assert_created()
        .assert_json_path("paused", true)
        .json();
    let url = format!("monitors/{}", created["id"].as_str().unwrap());

    api.put(&url, &website("Shop"))
        .await
        .assert_ok()
        .assert_json_path("paused", true);
    body["paused"] = json!(false);
    api.put(&url, &body).await.assert_ok().assert_json_path("paused", false);
    api.put(&url, &body).await.assert_ok();
    api.patch(&url, &json!({ "paused": true }))
        .await
        .assert_ok()
        .assert_json_path("paused", true);
    assert_eq!(
        events().await?,
        ["monitor.created", "monitor.resumed", "monitor.paused"]
    );

    Ok(())
}

#[laravel::test]
async fn a_patch_changes_only_what_it_names(app: Application) -> laravel::Result<()> {
    let api = Api::new(&app).await?;
    let created = api
        .post(
            "monitors",
            &json!({
                "name": "Shop",
                "probe": {
                    "type": "http",
                    "url": "https://shop.example.com",
                    "auth": { "type": "basic", "username": "uppy", "password": "hunter2" },
                },
                "interval_seconds": 120,
                "retries": 4,
                "reminder_minutes": 30,
                "tags": [{ "name": "client" }],
                "group": "Webshops",
                "alert_all_channels": false,
            }),
        )
        .await
        .assert_created()
        .json();
    let url = format!("monitors/{}", created["id"].as_str().unwrap());

    api.patch(&url, &json!({}))
        .await
        .assert_ok()
        .assert_exact_json(created.clone());

    let mut expected = created.clone();
    expected["name"] = json!("Webshop");
    expected["reminder_minutes"] = json!(null);
    let mut patched = api
        .patch(
            &url,
            &json!({ "name": "Webshop", "reminder_minutes": null, "tags": null }),
        )
        .await
        .assert_ok()
        .json();
    patched["updated_at"] = created["updated_at"].clone();
    assert_eq!(patched, expected);

    api.patch(
        &url,
        &json!({ "probe": { "type": "http", "url": "https://shop.example.com/up", "auth": { "type": "basic", "username": "uppy" } } }),
    )
    .await
    .assert_ok()
    .assert_json_path("probe.url", "https://shop.example.com/up");
    let probe = serde_json::to_value(&*Monitor::query().first_or_fail().await?.probe)?;
    assert_eq!(probe["auth"]["password"], "hunter2");

    // What is left has to make sense with what is sent...
    api.patch(&url, &json!({ "interval_seconds": 20, "timeout_seconds": 30 }))
        .await
        .assert_status(422);
    api.patch(&url, &json!({ "name": null }))
        .await
        .assert_invalid(&["name"]);
    api.patch(&url, &json!({ "interval_seconds": null }))
        .await
        .assert_invalid(&["interval_seconds"]);

    Ok(())
}

#[laravel::test]
async fn a_role_without_its_id_is_still_the_role_a_page_shows(app: Application) -> laravel::Result<()> {
    let api = Api::new(&app).await?;
    let a = Monitor::factory().create().await?;
    let b = Monitor::factory().create().await?;
    let c = Monitor::factory().create().await?;
    let mut body = json!({ "name": "Shop", "roles": [
        { "kind": "frontend", "monitors": [{ "id": a.id }] },
        { "kind": "database", "name": "Primary", "monitors": [{ "id": b.id }] },
        { "kind": "database", "name": "Primary", "monitors": [{ "id": c.id }] },
    ] });
    let service = api.put("services/by-key/shop", &body).await.assert_created().json();
    let role = |service: &Value, index: usize| service["roles"][index]["id"].clone();
    let page = json!({ "name": "Shop", "slug": "shop", "services": [
        { "id": service["id"], "roles": [{ "id": role(&service, 0) }, { "id": role(&service, 2) }] },
    ] });
    let shown = api.put("status-pages/by-key/shop", &page).await.assert_created().json();

    // Two roles with one name are told apart by their monitors, in whatever order they come...
    body["roles"] = json!([
        { "kind": "database", "name": "primary", "monitors": [{ "id": c.id }] },
        { "kind": "database", "name": "Primary", "monitors": [{ "id": b.id }] },
        { "kind": "frontend", "impact": "supporting", "monitors": [{ "id": a.id }] },
    ]);
    let changed = api.put("services/by-key/shop", &body).await.assert_ok().json();
    assert_eq!(role(&changed, 0), role(&service, 2));
    assert_eq!(role(&changed, 1), role(&service, 1));
    assert_eq!(role(&changed, 2), role(&service, 0));
    assert_eq!(
        api.get("status-pages/by-key/shop").await.json()["services"],
        shown["services"]
    );

    // An id goes before a name, and what nothing matches is removed...
    body["roles"] = json!([
        { "kind": "database", "name": "Primary", "monitors": [{ "id": c.id }] },
        { "id": role(&service, 2), "kind": "database", "name": "Replica", "monitors": [{ "id": b.id }] },
    ]);
    let changed = api.put("services/by-key/shop", &body).await.assert_ok().json();
    assert_eq!(role(&changed, 0), role(&service, 1));
    assert_eq!(role(&changed, 1), role(&service, 2));
    app.assert_database_count("service_roles", 2).await;

    Ok(())
}

#[laravel::test]
async fn a_service_is_muted_with_its_other_settings(app: Application) -> laravel::Result<()> {
    let api = Api::new(&app).await?;
    let monitor = Monitor::factory().create().await?;
    let mut body = json!({ "name": "Shop", "roles": [{ "kind": "api", "monitors": [{ "id": monitor.id }] }] });

    api.put("services/by-key/shop", &body)
        .await
        .assert_json_path("muted", false);
    body["muted"] = json!(true);
    api.put("services/by-key/shop", &body)
        .await
        .assert_json_path("muted", true);
    body.as_object_mut().unwrap().remove("muted");
    api.put("services/by-key/shop", &body)
        .await
        .assert_json_path("muted", true);
    assert_eq!(events().await?, ["service.created", "service.muted"]);

    Ok(())
}

#[laravel::test]
async fn ids_of_nothing_are_named_over_the_api(app: Application) -> laravel::Result<()> {
    let api = Api::new(&app).await?;
    let admin = User::query().first_or_fail().await?;
    let monitor = Monitor::factory().create().await?;
    let service = Service::factory().create().await?;
    let elsewhere = api
        .post(
            "services",
            &json!({ "name": "Shop", "roles": [{ "kind": "api", "monitors": [{ "id": monitor.id }] }] }),
        )
        .await
        .assert_created()
        .json();

    for (resource, field, body) in [
        (
            "status-pages",
            "monitor_ids",
            json!({ "name": "A", "slug": "a", "monitor_ids": [monitor.id, UNKNOWN] }),
        ),
        (
            "status-pages",
            "services",
            json!({ "name": "A", "slug": "a", "services": [{ "id": UNKNOWN }] }),
        ),
        // A role of another service is as good as none...
        (
            "status-pages",
            "services",
            json!({ "name": "A", "slug": "a", "services": [
                { "id": service.id, "roles": [{ "id": elsewhere["roles"][0]["id"] }] },
            ] }),
        ),
        (
            "maintenance-windows",
            "monitor_ids",
            json!({
                "title": "A",
                "starts_at": "2030-01-01T10:00:00Z",
                "ends_at": "2030-01-01T11:00:00Z",
                "monitor_ids": [monitor.id, UNKNOWN],
            }),
        ),
        (
            "services",
            "roles",
            json!({ "name": "A", "roles": [{ "kind": "api", "monitors": [{ "id": UNKNOWN }] }] }),
        ),
    ] {
        let answer = api.post(resource, &body).await.assert_invalid(&[field]).json();
        let message = answer["errors"][field][0].as_str().unwrap();
        assert!(message.contains("do not exist: "), "{message}");
        assert!(!message.contains(&monitor.id.to_string()), "{message}");
    }

    // Someone at a form may have had it open while the monitor went away...
    app.post("/status-pages")
        .acting_as(&admin)
        .json(json!({ "name": "A", "slug": "a", "monitor_ids": [monitor.id, UNKNOWN] }))
        .await
        .assert_redirect();
    assert_eq!(
        StatusPage::query().first_or_fail().await?.monitors().get().await?.len(),
        1
    );

    Ok(())
}

#[laravel::test]
async fn finished_maintenance_stays_finished_until_it_is_planned_anew(app: Application) -> laravel::Result<()> {
    // The clock of a Linux server is finer than what the database keeps, and so may be the times in a request...
    app.travel_to(laravel::now().timestamp() + 712.nanoseconds());
    let api = Api::new(&app).await?;
    let at = |minutes: i64| (laravel::now().timestamp() + minutes.minutes()).to_string();
    let once = json!({ "title": "Move", "starts_at": at(-10), "ends_at": at(60), "all_monitors": true });
    let daily = json!({
        "title": "Patches",
        "recurrence": {
            "frequency": "daily",
            "start_time": laravel::now().timestamp().strftime("%H:%M").to_string(),
            "duration_minutes": 60,
        },
        "all_monitors": true,
    });

    for (key, mut body) in [("once", once), ("daily", daily)] {
        let url = format!("maintenance-windows/by-key/{key}");
        let id = api
            .put(&url, &body)
            .await
            .assert_created()
            .assert_json_path("active", true)
            .json()["id"]
            .as_str()
            .unwrap()
            .to_string();
        app.travel(5.minutes());
        let finished = api
            .post(&format!("maintenance-windows/{id}/completion"), &json!({}))
            .await
            .assert_ok()
            .assert_json_path("active", false)
            .json();

        app.travel(1.minute());
        assert_eq!(api.put(&url, &body).await.assert_ok().json(), finished, "{key}");
        body["title"] = json!("Another title");
        api.put(&url, &body)
            .await
            .assert_ok()
            .assert_json_path("active", false)
            .assert_json_path("title", "Another title");

        match key {
            "once" => body["ends_at"] = json!(at(90)),
            _ => body["recurrence"]["duration_minutes"] = json!(90),
        }
        api.put(&url, &body).await.assert_ok().assert_json_path("active", true);
    }
    assert_eq!(MaintenanceWindow::query().count().await?, 2);

    Ok(())
}

#[laravel::test]
async fn a_channel_shows_its_open_settings_and_keeps_its_secrets(app: Application) -> laravel::Result<()> {
    let api = Api::new(&app).await?;
    let url = "notification-channels/by-key/ops";
    let config = async || {
        let channel = NotificationChannel::query().first_or_fail().await?;

        Ok::<Value, laravel::Error>(serde_json::to_value(&*channel.config)?)
    };

    // A server that asks for a login may have it in its address...
    let mut body = json!({
        "name": "Ops",
        "kind": "ntfy",
        "url": "https://uppy:hunter2@ntfy.example.com:8443/base?auth=hunter3#hunter4",
        "topic": "ops",
        "access_token": "tk_secret",
    });
    let created = api.put(url, &body).await;
    created
        .assert_created()
        .assert_json_path(
            "settings",
            json!({ "url": "https://ntfy.example.com:8443/base", "topic": "ops" }),
        )
        .assert_json_path("secrets_set", json!(["url", "access_token"]));
    assert!(!created.text().contains("hunter") && !created.text().contains("tk_secret"));

    body.as_object_mut().unwrap().remove("access_token");
    body["topic"] = json!("alerts");
    api.put(url, &body)
        .await
        .assert_ok()
        .assert_json_path("settings.topic", "alerts");
    assert_eq!(config().await?["access_token"], "tk_secret");

    // The token is not handed to another server...
    body["url"] = json!("https://elsewhere.example.com");
    api.put(url, &body).await.assert_invalid(&["access_token"]);
    body["access_token"] = json!(null);
    api.put(url, &body)
        .await
        .assert_ok()
        .assert_json_path("secrets_set", json!([]));
    assert_eq!(config().await?["access_token"], json!(null));

    let apprise = json!({
        "name": "Ops",
        "kind": "apprise",
        "url": "https://apprise.example.com",
        "config_key": "uppy",
        "username": "uppy",
        "password": "hunter2",
    });
    api.put(url, &apprise)
        .await
        .assert_ok()
        .assert_json_path("secrets_set", json!(["config_key", "password"]));
    let mut again = json!({ "name": "Ops", "kind": "apprise", "url": "https://apprise.example.com", "username": "uppy", "tags": "ops" });
    api.put(url, &again)
        .await
        .assert_ok()
        .assert_json_path("settings.tags", "ops");
    assert_eq!(config().await?["config_key"], "uppy");
    assert_eq!(config().await?["password"], "hunter2");
    again["username"] = json!("someone");
    api.put(url, &again).await.assert_invalid(&["password"]);

    let slack =
        json!({ "name": "Ops", "kind": "slack", "webhook_url": "https://hooks.slack.com/services/T0/B0/secret" });
    let shown = api.put(url, &slack).await;
    shown
        .assert_ok()
        .assert_json_path("settings", json!({}))
        .assert_json_path("secrets_set", json!(["webhook_url"]));
    assert!(!shown.text().contains("/services/"));

    Ok(())
}

#[laravel::test]
async fn a_server_address_sent_back_as_shown_keeps_its_login(app: Application) -> laravel::Result<()> {
    let api = Api::new(&app).await?;
    let hidden = "https://uppy:hunter2@alerts.example.com/base?auth=hunter3";

    for (kind, field, others) in [
        ("ntfy", "url", json!({ "topic": "ops", "access_token": "tk_secret" })),
        ("gotify", "url", json!({ "access_token": "tk_secret" })),
        (
            "matrix",
            "homeserver",
            json!({ "room_id": "!ops:example.com", "access_token": "tk_secret" }),
        ),
        (
            "apprise",
            "url",
            json!({ "config_key": "uppy", "username": "uppy", "password": "hunter4" }),
        ),
    ] {
        let url = format!("notification-channels/by-key/{kind}");
        let stored = async || {
            let channel = NotificationChannel::first_where(NotificationChannel::key.eq(kind)).await?;

            Ok::<Value, laravel::Error>(serde_json::to_value(&*channel.expect("it is there").config)?)
        };
        let mut body = json!({ "name": kind, "kind": kind });
        body[field] = json!(hidden);
        body.as_object_mut()
            .unwrap()
            .extend(others.as_object().unwrap().clone());
        let shown = api.put(&url, &body).await.assert_created().json();
        assert!(
            shown["secrets_set"].as_array().unwrap().contains(&json!(field)),
            "{shown}"
        );
        let before = stored().await?;

        let mut again = json!({ "name": kind, "kind": kind });
        again
            .as_object_mut()
            .unwrap()
            .extend(shown["settings"].as_object().unwrap().clone());
        assert_eq!(again[field], "https://alerts.example.com/base");
        api.put(&url, &again).await.assert_ok();
        assert_eq!(stored().await?, before, "{kind}");

        // The same with the secrets, as a tool that keeps them in its own files sends it...
        again
            .as_object_mut()
            .unwrap()
            .extend(others.as_object().unwrap().clone());
        api.put(&url, &again).await.assert_ok();
        assert_eq!(stored().await?, before, "{kind}");
    }

    Ok(())
}

#[laravel::test]
async fn a_probe_keeps_its_secrets_only_at_the_same_server(app: Application) -> laravel::Result<()> {
    let api = Api::new(&app).await?;
    let header = json!([{ "name": "Accept" , "value": "text/html" }, { "name": "X-Token", "value": "hunter2" }]);
    let known = json!([{ "name": "Accept", "value": "text/html" }, { "name": "X-Token" }]);
    let cases = [
        (
            "header",
            json!({ "headers": header }),
            json!({ "headers": known }),
            "probe.headers.1.value",
        ),
        (
            "bearer",
            json!({ "auth": { "type": "bearer", "token": "hunter2" } }),
            json!({ "auth": { "type": "bearer" } }),
            "probe.auth.token",
        ),
        (
            "basic",
            json!({ "auth": { "type": "basic", "username": "uppy", "password": "hunter2" } }),
            json!({ "auth": { "type": "basic", "username": "uppy" } }),
            "probe.auth.password",
        ),
    ];

    for (key, secret, left_out, field) in cases {
        let by_key = format!("monitors/by-key/{key}");
        let body = |url: &str, part: &Value| {
            let mut probe = json!({ "type": "http", "url": url });
            probe.as_object_mut().unwrap().extend(part.as_object().unwrap().clone());

            json!({ "name": key, "probe": probe })
        };
        let created = api
            .put(&by_key, &body("https://shop.example.com/", &secret))
            .await
            .assert_created()
            .json();
        let by_id = format!("monitors/{}", created["id"].as_str().unwrap());

        for elsewhere in [
            "http://shop.example.com/",
            "https://shop.example.com:8443/",
            "https://evil.example.com/",
            "https://shop.example.com@evil.example.com/",
            "https://evil.example.com\\@shop.example.com/",
        ] {
            let body = body(elsewhere, &left_out);
            api.put(&by_key, &body).await.assert_invalid(&[field]);
            api.put(&by_id, &body).await.assert_invalid(&[field]);
            api.patch(&by_id, &json!({ "probe": body["probe"] }))
                .await
                .assert_invalid(&[field]);
        }

        // The same server written another way, and another one with the secret or without the need for it...
        for (url, part) in [
            ("https://SHOP.example.com:443/up", &left_out),
            ("https://new.example.com/", &secret),
            ("https://newer.example.com/", &json!({})),
        ] {
            api.put(&by_key, &body(url, part)).await.assert_ok();
        }
    }

    Ok(())
}

#[laravel::test]
async fn a_form_saved_without_changes_changes_nothing(app: Application) -> laravel::Result<()> {
    let api = Api::new(&app).await?;
    let admin = User::query().first_or_fail().await?;
    api.post(
        "notification-channels",
        &json!({ "name": "Ops", "kind": "email", "to": "ops@example.com" }),
    )
    .await
    .assert_created();
    let channel = NotificationChannel::query().first_or_fail().await?;

    app.put(format!("/notifications/{}", channel.id))
        .acting_as(&admin)
        .json(json!({ "name": "Ops", "kind": "email", "to": "ops@example.com" }))
        .await
        .assert_redirect();

    assert_eq!(events().await?, ["channel.created"]);
    assert_eq!(
        NotificationChannel::query().first_or_fail().await?.updated_at,
        channel.updated_at
    );

    Ok(())
}
