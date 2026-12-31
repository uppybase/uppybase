use std::collections::{BTreeMap, BTreeSet};

use app::actions::services;
use app::models::{
    Announcement, ApiAccess, ApiKey, Backup, CheckResult, DayOfWeek, Frequency, Incident, IncidentMessage, Label,
    MaintenanceWindow, Monitor, MonitorEnvironment, MonitorGroup, NotificationChannel, PageService, PageServiceRole,
    Recurrence, Selector, Service, ServiceRole, ServiceRoleMember, StatusPage, Tag, User,
};
use laravel::http::client;
use laravel::model::{create, update};
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use serde_json::Value;

const METHODS: [&str; 5] = ["get", "post", "put", "patch", "delete"];
const UNKNOWN_ID: &str = "01a23667-f4a3-79b4-9c4d-36eaba60ccf6";
/// The id the examples use wherever they name a monitor.
const EXAMPLE_ID: &str = "0193a4f2-7c1e-7b3a-9d2c-5e8f1a2b3c4d";

async fn token_for(user: &User) -> laravel::Result<String> {
    let token = ApiKey::generate_token();

    create!(ApiKey {
        user,
        name: "CI",
        token_hash: ApiKey::hash(&token),
        token_prefix: ApiKey::prefix(&token),
    })
    .await?;

    Ok(token)
}

async fn document(app: &Application) -> Value {
    app.get("/api/v1/openapi.json").await.assert_ok().json()
}

/// Every documented operation as (method, path) with its operation object.
fn operations(document: &Value) -> BTreeMap<(String, String), Value> {
    let mut operations = BTreeMap::new();

    for (path, item) in document["paths"].as_object().unwrap() {
        for method in METHODS {
            if let Some(operation) = item.get(method) {
                operations.insert((method.to_uppercase(), path.clone()), operation.clone());
            }
        }
    }

    operations
}

/// Every route of the public API as the router knows it: (method, path) with the route's middleware.
async fn routes(app: &Application) -> BTreeMap<(String, String), Vec<String>> {
    let listed = app.command("route:list --json").await;
    let routes: Vec<Value> = serde_json::from_str(listed.output()).unwrap();
    let mut api = BTreeMap::new();

    for route in routes {
        let uri = route["uri"].as_str().unwrap();

        if !(uri.starts_with("/api/v1/") || uri.starts_with("/api/push/")) {
            continue;
        }

        let middleware: Vec<String> = serde_json::from_value(route["middleware"].clone()).unwrap();

        for method in route["methods"].as_array().unwrap() {
            let method = method.as_str().unwrap();

            if method != "HEAD" {
                api.insert((method.to_string(), uri.to_string()), middleware.clone());
            }
        }
    }

    api
}

async fn service_with(monitor: &Monitor) -> laravel::Result<Service> {
    let service = Service::factory().create().await?;
    let role = create!(ServiceRole::factory() { service_id: service.id }).await?;
    create!(ServiceRoleMember {
        service_role_id: role.id,
        monitor_id: monitor.id
    })
    .await?;

    Ok(service)
}

fn resolve<'a>(document: &'a Value, value: &'a Value) -> &'a Value {
    match value.get("$ref").and_then(Value::as_str) {
        Some(reference) => document
            .pointer(reference.trim_start_matches('#'))
            .unwrap_or_else(|| panic!("{reference} does not resolve")),
        None => value,
    }
}

fn is_public(operation: &Value) -> bool {
    operation.get("security") == Some(&json!([]))
}

fn fill(path: &str, ids: &BTreeMap<&str, String>) -> String {
    ids.iter().fold(path.to_string(), |path, (name, id)| {
        path.replace(&format!("{{{name}}}"), id)
    })
}

async fn send(app: &Application, method: &str, url: &str, token: Option<&str>, body: Option<&Value>) -> TestResponse {
    let request = match method {
        "GET" => app.get(url),
        "POST" => app.post(url),
        "PUT" => app.put(url),
        "PATCH" => app.patch(url),
        "DELETE" => app.delete(url),
        _ => unreachable!(),
    };
    let request = match token {
        Some(token) => request.token(token),
        None => request,
    };

    match body {
        Some(body) => request.json(body).await,
        None => request.header("accept", "application/json").await,
    }
}

/// The properties a schema allows, merging `allOf` parts.
fn properties(document: &Value, schema: &Value) -> (BTreeSet<String>, BTreeSet<String>) {
    let schema = resolve(document, schema);
    let mut allowed = BTreeSet::new();
    let mut required = BTreeSet::new();

    for part in schema["allOf"].as_array().into_iter().flatten() {
        let (more, needed) = properties(document, part);
        allowed.extend(more);
        required.extend(needed);
    }

    allowed.extend(
        schema["properties"]
            .as_object()
            .into_iter()
            .flatten()
            .map(|(key, _)| key.clone()),
    );
    required.extend(
        schema["required"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|key| key.as_str().unwrap().to_string()),
    );

    (allowed, required)
}

fn assert_matches(document: &Value, schema: &str, value: &Value) {
    let (allowed, required) = properties(document, &json!({ "$ref": format!("#/components/schemas/{schema}") }));
    let keys: BTreeSet<String> = value.as_object().unwrap().keys().cloned().collect();

    assert_eq!(keys, allowed, "{schema} is documented with other fields than {value}");
    assert!(required.is_subset(&keys), "{schema} requires {required:?}, got {value}");
}

#[laravel::test]
async fn the_document_describes_every_api_route_and_nothing_else(app: Application) -> laravel::Result<()> {
    let document = document(&app).await;
    let documented = operations(&document);
    let routes = routes(&app).await;

    let documented_keys: BTreeSet<_> = documented.keys().cloned().collect();
    let route_keys: BTreeSet<_> = routes.keys().cloned().collect();
    assert_eq!(
        route_keys.difference(&documented_keys).collect::<Vec<_>>(),
        Vec::<&(String, String)>::new(),
        "routes missing from resources/openapi.json"
    );
    assert_eq!(
        documented_keys.difference(&route_keys).collect::<Vec<_>>(),
        Vec::<&(String, String)>::new(),
        "documented operations without a route"
    );

    for (key, middleware) in &routes {
        let operation = &documented[key];
        let responses = &operation["responses"];
        let needs_key = middleware.iter().any(|name| name.contains("AuthenticateVia"));
        let is_closed_to_some = middleware.iter().any(|name| {
            [
                "require_write_access",
                "require_maintenance_access",
                "refuse_maintenance_keys",
            ]
            .iter()
            .any(|guard| name.ends_with(guard))
        });

        assert_eq!(
            !is_public(operation),
            needs_key,
            "{key:?}: security does not match the route"
        );
        assert_eq!(
            responses.get("401").is_some(),
            needs_key,
            "{key:?}: 401 does not match the route"
        );
        assert_eq!(
            responses.get("503").is_some(),
            needs_key,
            "{key:?}: 503 during a move does not match the route"
        );
        assert_eq!(
            responses.get("403").is_some(),
            is_closed_to_some,
            "{key:?}: 403 does not match the route"
        );
        assert_eq!(
            responses.get("429").is_some(),
            middleware.iter().any(|name| name.ends_with("throttle_api_key")),
            "{key:?}: 429 does not match the route"
        );
    }

    Ok(())
}

#[laravel::test]
async fn the_document_is_well_formed(app: Application) -> laravel::Result<()> {
    let document = document(&app).await;

    assert_eq!(document["openapi"], "3.1.0");
    assert!(document["info"]["title"].is_string() && document["info"]["version"].is_string());

    let mut references = Vec::new();
    collect_references(&document, &mut references);
    assert!(!references.is_empty());
    for reference in references {
        assert!(
            reference.starts_with("#/") && document.pointer(&reference[1..]).is_some(),
            "{reference} does not resolve"
        );
    }

    let tags: BTreeSet<&str> = document["tags"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tag| tag["name"].as_str().unwrap())
        .collect();
    let mut operation_ids = BTreeSet::new();

    for ((method, path), operation) in operations(&document) {
        let key = format!("{method} {path}");
        assert!(
            operation_ids.insert(operation["operationId"].as_str().unwrap().to_string()),
            "{key}: duplicate operationId"
        );
        assert!(operation["summary"].is_string(), "{key}: no summary");
        assert!(
            operation["tags"]
                .as_array()
                .unwrap()
                .iter()
                .all(|tag| tags.contains(tag.as_str().unwrap())),
            "{key}: undeclared tag"
        );

        let responses = operation["responses"].as_object().unwrap();
        assert!(
            responses.keys().any(|code| code.starts_with('2')),
            "{key}: no success response"
        );
        for (code, response) in responses {
            assert!(
                code.len() == 3 && code.parse::<u16>().is_ok(),
                "{key}: bad status {code}"
            );
            assert!(
                resolve(&document, response)["description"].is_string(),
                "{key}: {code} has no description"
            );
        }

        let declared: BTreeSet<String> = document["paths"][&path]["parameters"]
            .as_array()
            .into_iter()
            .flatten()
            .chain(operation["parameters"].as_array().into_iter().flatten())
            .map(|parameter| resolve(&document, parameter))
            .filter(|parameter| parameter["in"] == "path")
            .inspect(|parameter| assert_eq!(parameter["required"], true, "{key}: optional path parameter"))
            .map(|parameter| parameter["name"].as_str().unwrap().to_string())
            .collect();
        let templated: BTreeSet<String> = path
            .split('/')
            .filter_map(|segment| segment.strip_prefix('{')?.strip_suffix('}'))
            .map(str::to_string)
            .collect();
        assert_eq!(declared, templated, "{key}: path parameters do not match the path");
    }

    let probe = &document["components"]["schemas"]["Probe"];
    for (kind, reference) in probe["discriminator"]["mapping"].as_object().unwrap() {
        let pointer = json!({ "$ref": reference });
        let variant = resolve(&document, &pointer);
        assert_eq!(&variant["properties"]["type"]["const"], kind);
        assert!(
            probe["oneOf"]
                .as_array()
                .unwrap()
                .contains(&json!({ "$ref": reference }))
        );
    }

    Ok(())
}

fn collect_references(value: &Value, references: &mut Vec<String>) {
    match value {
        Value::Object(object) => {
            if let Some(Value::String(reference)) = object.get("$ref") {
                references.push(reference.clone());
            }
            object.values().for_each(|value| collect_references(value, references));
        }
        Value::Array(items) => items.iter().for_each(|value| collect_references(value, references)),
        _ => {}
    }
}

#[laravel::test]
async fn the_document_is_served_without_a_key_for_this_installation(app: Application) -> laravel::Result<()> {
    let document = document(&app).await;

    assert_eq!(
        document["servers"][0]["url"],
        laravel::config().app.url.trim_end_matches('/')
    );

    Ok(())
}

#[laravel::test]
async fn every_documented_guard_holds(app: Application) -> laravel::Result<()> {
    let document = document(&app).await;
    let viewer = User::factory().viewer().create().await?;
    let token = token_for(&viewer).await?;
    let for_deploys = ApiKey::generate_token();
    create!(ApiKey {
        user_id: None::<laravel::str::Uuid>,
        created_by_id: User::factory().create().await?.id,
        name: "Deploys",
        token_hash: ApiKey::hash(&for_deploys),
        token_prefix: ApiKey::prefix(&for_deploys),
        access: ApiAccess::Maintenance,
    })
    .await?;
    let ids = BTreeMap::from([
        ("monitor", UNKNOWN_ID.to_string()),
        ("status_page", UNKNOWN_ID.to_string()),
        ("notification_channel", UNKNOWN_ID.to_string()),
        ("maintenance_window", UNKNOWN_ID.to_string()),
        ("announcement", UNKNOWN_ID.to_string()),
        ("service", UNKNOWN_ID.to_string()),
        ("incident", UNKNOWN_ID.to_string()),
        ("incident_message", UNKNOWN_ID.to_string()),
        ("tag", UNKNOWN_ID.to_string()),
        ("monitor_group", UNKNOWN_ID.to_string()),
        ("monitor_environment", UNKNOWN_ID.to_string()),
        ("key", "nothing-has-this-key".to_string()),
    ]);

    for ((method, path), operation) in operations(&document) {
        // So many requests without a valid key would otherwise be told to slow down...
        app.travel(1.minutes());
        let url = fill(&path, &ids);
        let body = operation.get("requestBody").map(|_| json!({}));

        if operation["responses"].get("401").is_some() {
            send(&app, &method, &url, None, body.as_ref())
                .await
                .assert_unauthorized()
                .assert_json_path("message", "Unauthenticated.");
            send(&app, &method, &url, Some("uppy_not-a-real-key"), body.as_ref())
                .await
                .assert_unauthorized();
        }

        if operation["responses"].get("403").is_some() {
            // A viewer may read, so what is closed there is closed to a key for maintenance.
            let is_read = method == "GET" || path.ends_with("/apply/preview");
            let refused = if is_read { &for_deploys } else { &token };
            send(&app, &method, &url, Some(refused), body.as_ref())
                .await
                .assert_forbidden()
                .assert_json_path("message", "Forbidden");
        }

        if method == "GET" && operation["responses"].get("404").is_some() && path.contains("{monitor}") {
            send(&app, &method, &url, Some(&token), None)
                .await
                .assert_not_found()
                .assert_json_path("message", "Not Found");
        }
    }

    Ok(())
}

#[laravel::test]
async fn errors_are_json_everywhere_under_the_api(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let token = token_for(&admin).await?;

    for url in [
        "/api/v1/nope",
        "/api/v1/monitors/not-a-uuid",
        "/api/v1/status-pages/not-a-uuid",
    ] {
        app.get(url)
            .token(&token)
            .await
            .assert_not_found()
            .assert_exact_json(json!({ "message": "Not Found" }));
    }

    for (url, id) in [
        ("/api/v1/monitors", UNKNOWN_ID),
        ("/api/v1/status-pages", UNKNOWN_ID),
        ("/api/v1/notification-channels", UNKNOWN_ID),
        ("/api/v1/maintenance-windows", UNKNOWN_ID),
        ("/api/v1/services", UNKNOWN_ID),
        ("/api/v1/tags", UNKNOWN_ID),
        ("/api/v1/groups", UNKNOWN_ID),
        ("/api/v1/environments", UNKNOWN_ID),
        ("/api/v1/incidents", UNKNOWN_ID),
    ] {
        app.get(format!("{url}/{id}"))
            .token(&token)
            .await
            .assert_not_found()
            .assert_exact_json(json!({ "message": "Not Found" }));
    }

    app.patch("/api/v1/monitors")
        .token(&token)
        .await
        .assert_status(405)
        .assert_exact_json(json!({ "message": "Method Not Allowed" }));

    app.post("/api/v1/status-pages")
        .token(&token)
        .header("content-type", "application/json")
        .body("{nope")
        .await
        .assert_status(400)
        .assert_json_path_where("message", |message: String| message.starts_with("Invalid JSON body"));

    app.post("/api/push/nope")
        .await
        .assert_not_found()
        .assert_json_path_where("message", |message: String| !message.is_empty());

    Ok(())
}

#[laravel::test]
async fn the_request_examples_work(app: Application) -> laravel::Result<()> {
    let _http = client::fake();
    let document = document(&app).await;
    let admin = User::factory().create().await?;
    let token = token_for(&admin).await?;
    let announcement = Announcement::factory().create().await?;
    // An example that names a monitor gets one that sits in no service yet...
    let free_monitor = Monitor::factory().create().await?.id.to_string();
    let elsewhere = Service::factory().create().await?;
    let incident = create!(Incident {
        service_id: elsewhere.id,
        started_at: laravel::now(),
    })
    .await?;
    let ids = BTreeMap::from([
        ("key", "an-example".to_string()),
        ("incident", incident.id.to_string()),
        ("tag", Tag::factory().create().await?.id.to_string()),
        ("monitor_group", MonitorGroup::factory().create().await?.id.to_string()),
        (
            "monitor_environment",
            MonitorEnvironment::factory().create().await?.id.to_string(),
        ),
        (
            "service",
            service_with(&Monitor::factory().create().await?).await?.id.to_string(),
        ),
        ("monitor", Monitor::factory().create().await?.id.to_string()),
        ("status_page", announcement.status_page_id.to_string()),
        ("announcement", announcement.id.to_string()),
        (
            "notification_channel",
            NotificationChannel::factory().create().await?.id.to_string(),
        ),
        (
            "maintenance_window",
            MaintenanceWindow::factory()
                .covering_all()
                .create()
                .await?
                .id
                .to_string(),
        ),
    ]);
    let mut tried = 0;

    for ((method, path), operation) in operations(&document) {
        let Some(body) = operation.get("requestBody") else {
            continue;
        };
        let content = &resolve(&document, body)["content"];

        // What a job printed is plain text, for which any example will do.
        if content.get("text/plain").is_some() {
            continue;
        }

        let examples = content["application/json"]["examples"]
            .as_object()
            .unwrap_or_else(|| panic!("{method} {path} has no examples"))
            .clone();

        // Whatever other examples create at the key is removed again, so there is no work to renew...
        let to_renew = if path.ends_with("/by-key/{key}/renewal") {
            Some(create!(MaintenanceWindow::factory().covering_all() { key: Some("an-example") }).await?)
        } else {
            None
        };

        for (name, example) in examples {
            let body: Value = serde_json::from_str(&example["value"].to_string().replace(EXAMPLE_ID, &free_monitor))?;
            let response = send(&app, &method, &fill(&path, &ids), Some(&token), Some(&body)).await;
            assert!(
                response.status().is_success(),
                "{method} {path} example {name}: {} {}",
                response.status(),
                response.text()
            );
            tried += 1;

            // An incident is history, which nobody can remove...
            if path.ends_with("/incidents") {
                continue;
            }

            // Created examples are removed again, so examples that share a unique slug don't collide...
            if response.status() == 201 {
                let collection = path.trim_end_matches("/by-key/{key}");
                let id = response.json()["id"].as_str().unwrap().to_string();
                send(
                    &app,
                    "DELETE",
                    &format!("{}/{id}", fill(collection, &ids)),
                    Some(&token),
                    None,
                )
                .await
                .assert_no_content();
            }
        }

        if let Some(window) = to_renew {
            window.delete().await?;
        }
    }

    assert!(tried >= 15, "only {tried} examples were tried");

    Ok(())
}

#[laravel::test]
async fn responses_have_exactly_the_documented_fields(app: Application) -> laravel::Result<()> {
    let document = document(&app).await;
    let viewer = User::factory().viewer().create().await?;
    let token = token_for(&viewer).await?;
    let monitor = Monitor::factory().create().await?;
    let push = Monitor::factory().push().create().await?;
    create!(CheckResult::factory() { monitor: &monitor }).await?;
    create!(Incident {
        monitor: &monitor,
        cause: "Timed out",
        started_at: laravel::now(),
    })
    .await?;
    let page = StatusPage::factory().create().await?;
    page.monitors().attach(&monitor).await?;
    let on_page = service_with(&push).await?;
    let placed = create!(PageService {
        status_page_id: page.id,
        service_id: on_page.id,
        position: 0
    })
    .await?;
    create!(PageServiceRole {
        page_service_id: placed.id,
        service_role_id: on_page.roles().first_or_fail().await?.id,
    })
    .await?;
    let channel = NotificationChannel::factory().create().await?;

    let shown = app
        .get(format!("/api/v1/monitors/{}", monitor.id))
        .token(&token)
        .await
        .json();
    assert_matches(&document, "Monitor", &shown);
    assert_matches(&document, "HttpProbe", &shown["probe"]);
    let shown = app
        .get(format!("/api/v1/monitors/{}", push.id))
        .token(&token)
        .await
        .json();
    assert_matches(&document, "PushProbe", &shown["probe"]);
    let group = MonitorGroup::factory().create().await?;
    let environment = MonitorEnvironment::factory().create().await?;
    let grouped = create!(Monitor::factory() {
        group_id: Some(group.id),
        environment_id: Some(environment.id),
    })
    .await?;
    let shown = app
        .get(format!("/api/v1/monitors/{}", grouped.id))
        .token(&token)
        .await
        .json();
    assert_matches(&document, "Monitor", &shown);
    assert_matches(&document, "Group", &shown["group"]);
    assert_matches(&document, "Environment", &shown["environment"]);
    Tag::factory().create().await?;
    for (path, schema) in [("tags", "Tag"), ("groups", "Group"), ("environments", "Environment")] {
        let listed = app.get(format!("/api/v1/{path}")).token(&token).await.json();
        assert_matches(&document, schema, &listed[0]);
    }

    let results = app
        .get(format!("/api/v1/monitors/{}/results", monitor.id))
        .token(&token)
        .await
        .json();
    assert_matches(&document, "CheckResultPage", &results);
    assert_matches(&document, "CheckResult", &results["data"][0]);

    let incidents = app.get("/api/v1/incidents").token(&token).await.json();
    assert_matches(&document, "IncidentPage", &incidents);
    assert_matches(&document, "Incident", &incidents["data"][0]);
    let shown = app
        .get(format!(
            "/api/v1/incidents/{}",
            incidents["data"][0]["id"].as_str().unwrap()
        ))
        .token(&token)
        .await
        .json();
    assert_eq!(shown, incidents["data"][0]);

    let of_service = create!(Incident {
        service_id: on_page.id,
        started_at: laravel::now(),
    })
    .await?;
    create!(IncidentMessage {
        incident_id: of_service.id,
        body: "On it",
        posted_at: laravel::now(),
    })
    .await?;
    let updates = app
        .get(format!("/api/v1/incidents/{}/updates", of_service.id))
        .token(&token)
        .await
        .json();
    assert_matches(&document, "IncidentUpdate", &updates[0]);

    let uptime = app
        .get(format!("/api/v1/monitors/{}/uptime", monitor.id))
        .token(&token)
        .await
        .json();
    assert_matches(&document, "Uptime", &uptime);
    assert_matches(&document, "UptimeBucket", &uptime["buckets"][0]);

    let shown = app
        .get(format!("/api/v1/status-pages/{}", page.id))
        .token(&token)
        .await
        .json();
    assert_matches(&document, "StatusPage", &shown);
    assert_matches(&document, "PageService", &shown["services"][0]);
    assert_matches(&document, "PageServiceRole", &shown["services"][0]["roles"][0]);

    let announcement = create!(Announcement::factory() { status_page: &page }).await?;
    let shown = app
        .get(format!(
            "/api/v1/status-pages/{}/announcements/{}",
            page.id, announcement.id
        ))
        .token(&token)
        .await
        .json();
    assert_matches(&document, "Announcement", &shown);

    let shown = app
        .get(format!("/api/v1/notification-channels/{}", channel.id))
        .token(&token)
        .await
        .json();
    assert_matches(&document, "NotificationChannel", &shown);

    let once = MaintenanceWindow::factory().create().await?;
    once.monitors().attach(&monitor).await?;
    let mut once = once;
    let tag = Tag::factory().create().await?;
    update!(once {
        selector: Some(Selector {
            tags: Some(vec![Label {
                id: tag.id,
                name: tag.name
            }]),
            ..Selector::default()
        }),
    })
    .await?;
    let shown = app
        .get(format!("/api/v1/maintenance-windows/{}", once.id))
        .token(&token)
        .await
        .json();
    assert_matches(&document, "MaintenanceWindow", &shown);
    assert_matches(&document, "Occurrence", &shown["next_occurrence"]);
    assert_matches(&document, "MaintenanceSelector", &shown["selector"]);

    let service = service_with(&monitor).await?;
    let needed = Service::factory().create().await?;
    services::set_dependencies(
        &service,
        vec![services::DependencySettings {
            service_id: needed.id,
            impact: None,
        }],
    )
    .await?;
    let shown = app
        .get(format!("/api/v1/services/{}", service.id))
        .token(&token)
        .await
        .json();
    assert_matches(&document, "Service", &shown);
    assert_matches(&document, "ServiceNeighbour", &shown["depends_on"][0]);
    assert_matches(&document, "ServiceRole", &shown["roles"][0]);
    assert_matches(&document, "ServiceRoleMonitor", &shown["roles"][0]["monitors"][0]);

    Backup::factory().create().await?;
    let admin_token = token_for(&User::factory().create().await?).await?;
    let backups = app.get("/api/v1/backups").token(&admin_token).await.json();
    assert_matches(&document, "Backup", &backups[0]);

    let recurrences = [
        ("DailyRecurrence", Frequency::Daily),
        (
            "WeeklyRecurrence",
            Frequency::Weekly {
                weekdays: vec![DayOfWeek::Monday],
            },
        ),
        ("MonthlyRecurrence", Frequency::Monthly { day_of_month: 1 }),
    ];
    for (schema, frequency) in recurrences {
        let recurrence = Recurrence {
            frequency,
            start_time: "02:00".parse().unwrap(),
            duration_minutes: 60,
            timezone: "UTC".into(),
            until: None,
        };
        let window = MaintenanceWindow::factory()
            .covering_all()
            .repeating(recurrence)
            .create()
            .await?;
        let shown = app
            .get(format!("/api/v1/maintenance-windows/{}", window.id))
            .token(&token)
            .await
            .json();
        assert_matches(&document, "MaintenanceWindow", &shown);
        assert_matches(&document, schema, &shown["recurrence"]);
    }

    let sent = json!({
        "version": 1,
        "managed_by": { "tool": "uppy" },
        "monitors": [{ "key": "shop", "name": "Shop", "probe": { "type": "ping", "host": "example.com" } }],
    });
    let planned = app
        .post("/api/v1/apply/preview")
        .token(&token)
        .json(sent)
        .await
        .assert_ok()
        .json();
    assert_matches(&document, "ApplyResult", &planned);

    Ok(())
}

#[laravel::test]
async fn the_reference_page_renders_the_document(app: Application) -> laravel::Result<()> {
    let viewer = User::factory().viewer().create().await?;

    app.get("/settings/api-reference")
        .acting_as(&viewer)
        .await
        .assert_inertia()
        .component("settings/ApiReference")
        .equals("document.openapi", "3.1.0")
        .has("document.paths");

    app.get("/settings/api-reference").await.assert_redirect_to("/login");

    Ok(())
}
