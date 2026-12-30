use app::models::{ApiAccess, ApiKey, LogEntry, MaintenanceWindow, Monitor, Role, Tag, User};
use laravel::model::{create, update};
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use serde_json::Value;

const WINDOWS: &str = "/api/v1/maintenance-windows";
const DEPLOY: &str = "/api/v1/maintenance-windows/by-key/deploy-shop";

async fn key(access: ApiAccess, owner: Option<&User>) -> laravel::Result<String> {
    let token = ApiKey::generate_token();

    create!(ApiKey {
        user_id: owner.map(|user| user.id),
        name: "deploy",
        token_hash: ApiKey::hash(&token),
        token_prefix: ApiKey::prefix(&token),
        access,
    })
    .await?;

    Ok(token)
}

struct Script<'a> {
    app: &'a Application,
    token: String,
}

impl<'a> Script<'a> {
    async fn new(app: &'a Application, access: ApiAccess) -> laravel::Result<Self> {
        Ok(Self {
            app,
            token: key(access, None).await?,
        })
    }

    async fn put(&self, url: &str, body: Value) -> TestResponse {
        self.app.put(url).token(&self.token).json(body).await
    }

    async fn post(&self, url: &str, body: Value) -> TestResponse {
        self.app.post(url).token(&self.token).json(body).await
    }

    async fn get(&self, url: &str) -> TestResponse {
        self.app.get(url).token(&self.token).await
    }
}

fn deploy() -> Value {
    json!({ "title": "Deploy", "duration_minutes": 15, "selector": { "tags": ["acme"] } })
}

async fn acme() -> laravel::Result<Monitor> {
    let monitor = Monitor::factory().create().await?;
    let tag = create!(Tag::factory() { name: "acme" }).await?;
    monitor.tags().attach(&tag).await?;

    Ok(monitor)
}

fn at(timestamp: &str) -> Timestamp {
    timestamp.parse().unwrap()
}

async fn events() -> laravel::Result<Vec<String>> {
    LogEntry::query()
        .order_by(LogEntry::id.asc())
        .pluck(LogEntry::event)
        .await
}

#[laravel::test]
async fn a_deploy_starts_renews_and_finishes_with_one_key_every_time(app: Application) -> laravel::Result<()> {
    app.travel_to(at("2027-01-05T12:00:00Z"));
    acme().await?;
    let script = Script::new(&app, ApiAccess::Maintenance).await?;

    let started = script
        .put(DEPLOY, deploy())
        .await
        .assert_created()
        .assert_json_path("active", true)
        .assert_json_path("starts_at", json!(at("2027-01-05T12:00:00Z")))
        .assert_json_path("ends_at", json!(at("2027-01-05T12:15:00Z")))
        .assert_json_path("monitor_count", 1)
        .json();
    // The answer got lost and the script asks again.
    assert_eq!(script.put(DEPLOY, deploy()).await.assert_ok().json(), started);

    // At least ten minutes from now, however often that is said.
    let renewal = format!("{DEPLOY}/renewal");
    script
        .post(&renewal, json!({ "minutes": 10 }))
        .await
        .assert_ok()
        .assert_json_path("updated_at", started["updated_at"].clone());
    app.travel_to(at("2027-01-05T12:10:00Z"));
    for _ in 0..2 {
        script
            .post(&renewal, json!({ "minutes": 10 }))
            .await
            .assert_ok()
            .assert_json_path("ends_at", json!(at("2027-01-05T12:20:00Z")));
    }

    app.travel_to(at("2027-01-05T12:12:00Z"));
    for _ in 0..2 {
        script
            .post(&format!("{DEPLOY}/completion"), json!({}))
            .await
            .assert_ok()
            .assert_json_path("active", false)
            .assert_json_path("ends_at", json!(at("2027-01-05T12:12:00Z")))
            .assert_json_path("monitor_count", json!(null));
        app.travel(1.minute());
    }
    // A renewal that comes in late does not bring it back.
    script.post(&renewal, json!({ "minutes": 10 })).await.assert_status(409);

    // The next deploy, by the same script.
    app.travel_to(at("2027-01-06T09:00:00Z"));
    script
        .put(DEPLOY, deploy())
        .await
        .assert_ok()
        .assert_json_path("id", started["id"].clone())
        .assert_json_path("active", true)
        .assert_json_path("starts_at", json!(at("2027-01-06T09:00:00Z")))
        .assert_json_path("ends_at", json!(at("2027-01-06T09:15:00Z")));
    // It broke off and left its window behind. The one after it still gets the time it counts on.
    app.travel_to(at("2027-01-06T09:14:00Z"));
    script
        .put(DEPLOY, deploy())
        .await
        .assert_ok()
        .assert_json_path("starts_at", json!(at("2027-01-06T09:00:00Z")))
        .assert_json_path("ends_at", json!(at("2027-01-06T09:29:00Z")));

    assert_eq!(MaintenanceWindow::query().count().await?, 1);
    assert_eq!(
        events().await?,
        [
            "maintenance.started",
            "maintenance.extended",
            "maintenance.finished",
            "maintenance.started",
            "maintenance.extended",
        ]
    );

    Ok(())
}

#[laravel::test]
async fn a_post_starts_work_the_same_way(app: Application) -> laravel::Result<()> {
    app.freeze_second();
    acme().await?;
    let script = Script::new(&app, ApiAccess::Write).await?;
    let mut body = deploy();
    body["key"] = json!("deploy-shop");

    let id = script.post(WINDOWS, body.clone()).await.assert_created().json()["id"].clone();
    script.post(WINDOWS, body).await.assert_ok().assert_json_path("id", id);
    // Without a key there is nothing to recognize it by.
    script.post(WINDOWS, deploy()).await.assert_created();
    assert_eq!(MaintenanceWindow::query().count().await?, 2);

    Ok(())
}

#[laravel::test]
async fn a_start_replaces_no_plan_and_lasts_a_day_at_most(app: Application) -> laravel::Result<()> {
    acme().await?;
    let script = Script::new(&app, ApiAccess::Write).await?;
    let nightly = json!({
        "title": "Nightly",
        "recurrence": { "frequency": "daily", "start_time": "02:00", "duration_minutes": 60 },
        "all_monitors": true,
    });
    let later = json!({
        "title": "Move",
        "starts_at": laravel::now().plus(1.hour()).timestamp(),
        "ends_at": laravel::now().plus(2.hours()).timestamp(),
        "all_monitors": true,
    });

    for (name, plan) in [("nightly", nightly), ("later", later)] {
        let url = format!("{WINDOWS}/by-key/{name}");
        let window = script.put(&url, plan).await.assert_created().json();

        script
            .put(&url, deploy())
            .await
            .assert_status(409)
            .assert_json_path("id", window["id"].clone());
        assert_eq!(script.get(&url).await.json(), window);
        script
            .post(&format!("{url}/renewal"), json!({ "minutes": 10 }))
            .await
            .assert_status(409);
    }
    // What has yet to begin cannot be ended: it would begin all the same.
    script
        .post(&format!("{WINDOWS}/by-key/later/completion"), json!({}))
        .await
        .assert_status(409);

    for (field, value) in [
        ("duration_minutes", json!(1441)),
        ("duration_minutes", json!(0)),
        ("starts_at", json!("2099-01-01T00:00:00Z")),
        (
            "recurrence",
            json!({ "frequency": "daily", "start_time": "02:00", "duration_minutes": 60 }),
        ),
    ] {
        let mut body = deploy();
        body[field] = value;
        script
            .put(DEPLOY, body)
            .await
            .assert_unprocessable()
            .assert_invalid(&["duration_minutes"]);
    }
    let window = script.put(DEPLOY, deploy()).await.assert_created().json();
    script
        .put(&format!("{WINDOWS}/{}", window["id"].as_str().unwrap()), deploy())
        .await
        .assert_unprocessable()
        .assert_invalid(&["duration_minutes"]);
    script
        .post(&format!("{DEPLOY}/renewal"), json!({ "minutes": 1441 }))
        .await
        .assert_unprocessable()
        .assert_invalid(&["minutes"]);

    Ok(())
}

#[laravel::test]
async fn a_maintenance_key_reaches_only_maintenance(app: Application) -> laravel::Result<()> {
    const OPEN: [&str; 9] = [
        "GET /api/v1/maintenance-windows/by-key/{key}",
        "GET /api/v1/maintenance-windows/{maintenance_window}",
        "POST /api/v1/maintenance-windows",
        "POST /api/v1/maintenance-windows/preview",
        "PUT /api/v1/maintenance-windows/by-key/{key}",
        "POST /api/v1/maintenance-windows/by-key/{key}/completion",
        "POST /api/v1/maintenance-windows/by-key/{key}/renewal",
        "POST /api/v1/maintenance-windows/{maintenance_window}/completion",
        "POST /api/v1/maintenance-windows/{maintenance_window}/renewal",
    ];
    let token = key(ApiAccess::Maintenance, None).await?;
    let listed = app.command("route:list --json").await;
    let routes: Vec<Value> = serde_json::from_str(listed.output())?;
    let mut opened: Vec<String> = Vec::new();
    let mut closed = 0;

    for route in routes {
        let uri = route["uri"].as_str().unwrap();
        let is_guarded = route["middleware"].to_string().contains("AuthenticateVia");

        if !uri.starts_with("/api/v1/") || !is_guarded {
            continue;
        }

        for method in route["methods"].as_array().unwrap() {
            let method = method.as_str().unwrap();
            let url: String = uri
                .split('/')
                .map(|part| {
                    if part.starts_with('{') {
                        "01a23667-f4a3-79b4-9c4d-36eaba60ccf6"
                    } else {
                        part
                    }
                })
                .collect::<Vec<_>>()
                .join("/");
            let request = match method {
                "GET" => app.get(&url),
                "POST" => app.post(&url),
                "PUT" => app.put(&url),
                "PATCH" => app.patch(&url),
                "DELETE" => app.delete(&url),
                _ => continue,
            };
            // One it may use gets further than its access: to an unknown id or an empty body.
            match request.token(&token).json(json!({})).await.status().as_u16() {
                403 => closed += 1,
                _ => opened.push(format!("{method} {uri}")),
            }
        }
    }

    opened.sort();
    let mut open = OPEN;
    open.sort_unstable();
    assert_eq!(opened, open);
    assert!(closed > 60, "only {closed} routes were closed");

    Ok(())
}

#[laravel::test]
async fn a_maintenance_key_only_starts_modest_work_and_sees_only_its_own(app: Application) -> laravel::Result<()> {
    let monitor = acme().await?;
    let script = Script::new(&app, ApiAccess::Maintenance).await?;
    let others = Script::new(&app, ApiAccess::Maintenance).await?;
    let admin = Script::new(&app, ApiAccess::Write).await?;
    let plan = json!({
        "title": "Move",
        "starts_at": laravel::now().timestamp(),
        "ends_at": laravel::now().plus(30.days()).timestamp(),
        "monitor_ids": [monitor.id],
    });
    let mut everything = json!({ "title": "Deploy", "duration_minutes": 15, "all_monitors": true });

    for body in [&plan, &everything] {
        script.post(WINDOWS, body.clone()).await.assert_forbidden();
        script.put(DEPLOY, body.clone()).await.assert_forbidden();
    }
    everything["selector"] = json!({ "tags": ["acme"] });
    script.put(DEPLOY, everything).await.assert_forbidden();
    assert_eq!(MaintenanceWindow::query().count().await?, 0);

    for (owner, name) in [(&others, "theirs"), (&admin, "planned")] {
        let url = format!("{WINDOWS}/by-key/{name}");
        let window = owner.put(&url, deploy()).await.assert_created().json();
        let by_id = format!("{WINDOWS}/{}", window["id"].as_str().unwrap());

        for url in [&url, &by_id] {
            script.get(url).await.assert_not_found();
            script
                .post(&format!("{url}/completion"), json!({}))
                .await
                .assert_not_found();
            script
                .post(&format!("{url}/renewal"), json!({ "minutes": 60 }))
                .await
                .assert_not_found();
        }
        script.put(&url, deploy()).await.assert_status(409);
        assert_eq!(owner.get(&url).await.assert_ok().json(), window);
    }

    // An admin who has its window cover everything takes it over.
    script.put(DEPLOY, deploy()).await.assert_created();
    script.get(DEPLOY).await.assert_ok();
    let mut window = MaintenanceWindow::first_where(MaintenanceWindow::key.eq("deploy-shop"))
        .await?
        .unwrap();
    update!(window { all_monitors: true }).await?;
    script
        .post(&format!("{DEPLOY}/renewal"), json!({ "minutes": 60 }))
        .await
        .assert_not_found();

    Ok(())
}

#[laravel::test]
async fn only_admins_make_maintenance_keys_and_a_demoted_one_loses_theirs(app: Application) -> laravel::Result<()> {
    acme().await?;
    let mut admin = User::factory().create().await?;
    let viewer = User::factory().viewer().create().await?;
    let form = json!({ "name": "deploy", "owner": "personal", "access": "maintenance", "lifetime": "90_days" });

    app.post("/settings/api-keys")
        .acting_as(&viewer)
        .json(form.clone())
        .await
        .assert_invalid(&["access"]);
    app.post("/settings/api-keys")
        .acting_as(&admin)
        .json(form)
        .await
        .assert_redirect_to("/settings/api-keys");
    assert_eq!(ApiKey::query().pluck(ApiKey::access).await?, [ApiAccess::Maintenance]);

    let token = key(ApiAccess::Maintenance, Some(&admin)).await?;
    app.put(DEPLOY).token(&token).json(deploy()).await.assert_created();
    update!(admin { role: Role::Viewer }).await?;
    app.put(DEPLOY).token(&token).json(deploy()).await.assert_forbidden();

    app.command("api-key:create deploy --access maintenance --lifetime never")
        .await
        .assert_successful();
    assert!(
        ApiKey::query()
            .filter(ApiKey::user_id.is_null())
            .filter(ApiKey::access.eq(ApiAccess::Maintenance))
            .exists()
            .await?
    );

    Ok(())
}
