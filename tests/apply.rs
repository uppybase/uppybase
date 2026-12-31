//! A whole configuration sent at once: what it would do, doing it, and leaving alone what is right already.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use app::actions::monitors;
use app::jobs::DeleteMonitors;
use app::models::{
    ApiAccess, ApiKey, CheckResult, HttpAuth, LogEntry, MaintenanceWindow, ManagedBy, Monitor, MonitorGroup,
    NotificationChannel, Probe, Service, StatusPage, Tag, User,
};
use laravel::db;
use laravel::model::{create, update};
use laravel::queue;
use laravel::str::Uuid;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use serde_json::Value;

const APPLY: &str = "/api/v1/apply";
const PREVIEW: &str = "/api/v1/apply/preview";

struct Client<'a> {
    app: &'a Application,
    write: String,
    read: String,
}

async fn key(user: &User, access: ApiAccess) -> laravel::Result<String> {
    let token = ApiKey::generate_token();
    create!(ApiKey {
        user: user,
        name: "CI",
        token_hash: ApiKey::hash(&token),
        token_prefix: ApiKey::prefix(&token),
        access,
    })
    .await?;

    Ok(token)
}

impl<'a> Client<'a> {
    async fn new(app: &'a Application) -> laravel::Result<Self> {
        let user = User::factory().create().await?;

        Ok(Self {
            app,
            write: key(&user, ApiAccess::Write).await?,
            read: key(&user, ApiAccess::Read).await?,
        })
    }

    async fn send(&self, path: &str, token: &str, document: &Value) -> TestResponse {
        self.app.post(path).token(token).json(document).await
    }

    async fn apply(&self, document: &Value) -> Value {
        let answer = self.send(APPLY, &self.write, document).await;

        answer.assert_ok().json()
    }

    async fn preview(&self, document: &Value) -> Value {
        let answer = self.send(PREVIEW, &self.write, document).await;

        answer.assert_ok().json()
    }

    /// Both endpoints say no, for the same reason.
    async fn refused(&self, status: u16, code: &str, document: &Value) -> Value {
        let preview = self.send(PREVIEW, &self.write, document).await;
        let preview = preview.assert_status(status).json();
        let applied = self.send(APPLY, &self.write, document).await;
        let applied = applied.assert_status(status).json();

        assert_eq!(applied["code"], code, "{applied}");
        assert_eq!(applied, preview);

        applied
    }
}

fn document(monitors: Value) -> Value {
    json!({
        "version": 1,
        "managed_by": { "tool": "uppy", "scope": "production" },
        "monitors": monitors,
    })
}

fn with(mut document: Value, part: &str, value: Value) -> Value {
    document[part] = value;
    document
}

fn ping(key: &str) -> Value {
    json!({ "key": key, "name": key, "probe": { "type": "ping", "host": "example.com" } })
}

fn http(key: &str, auth: Value) -> Value {
    json!({ "key": key, "name": key, "probe": { "type": "http", "url": "https://example.com", "auth": auth } })
}

fn ours() -> ManagedBy {
    ManagedBy {
        tool: "uppy".to_owned(),
        scope: Some("production".to_owned()),
    }
}

async fn monitor(key: &str) -> laravel::Result<Monitor> {
    Monitor::query().filter(Monitor::key.eq(key)).first_or_fail().await
}

fn paths(refusal: &Value) -> Vec<&str> {
    let errors = refusal["errors"].as_array().unwrap();

    errors.iter().map(|error| error["path"].as_str().unwrap()).collect()
}

/// A monitor of every type, with something in every field.
fn everything() -> Value {
    let probes = [
        json!({
            "type": "http", "url": "https://example.com/health", "method": "POST", "body": " {} ",
            "headers": [{ "name": "X-Key", "value": "one" }, { "name": "X-Key", "value": "two" }],
            "auth": { "type": "basic", "username": "me", "password": "secret" },
            "accepted_statuses": ["200-204", "401"], "ignore_tls_errors": true, "max_redirects": 3,
            "keyword": "ok", "keyword_absent": true,
            "json": { "path": "status", "operator": "greater_than", "value": "3" },
        }),
        json!({ "type": "http", "url": "https://example.com", "auth": { "type": "bearer", "token": "secret" } }),
        json!({ "type": "tcp", "host": "example.com", "port": 22 }),
        json!({ "type": "ping", "host": "example.com" }),
        json!({ "type": "dns", "hostname": "example.com", "record_type": "MX", "expected": "mail" }),
        json!({ "type": "certificate", "host": "example.com", "port": 443, "min_days_remaining": 14 }),
        json!({ "type": "domain", "domain": "example.com", "min_days_remaining": 30 }),
        json!({ "type": "push" }),
        json!({
            "type": "push", "grace_seconds": 600, "max_run_seconds": 900,
            "schedule": { "expression": "0 3 * * *", "timezone": "Europe/Amsterdam" },
        }),
    ];
    let monitors = probes.into_iter().enumerate().map(|(index, probe)| {
        json!({
            "key": format!("monitor-{index}"),
            "name": format!(" Monitor {index} "),
            "probe": probe,
            "interval_seconds": 300,
            "timeout_seconds": 20,
            "retries": 1,
            "retry_interval_seconds": 30,
            "reminder_minutes": 60,
            "degraded_after_ms": 500,
            "certificate_warning_days": 7,
            "tags": ["Client", "client", "web"],
            "group": "Shops",
            "environment": "Production",
            "notification_channels": ["ops"],
        })
    });

    document(monitors.collect())
}

#[laravel::test]
async fn it_creates_what_the_preview_said_and_does_nothing_the_second_time(app: Application) -> laravel::Result<()> {
    app.freeze_second();
    let client = Client::new(&app).await?;
    create!(NotificationChannel::factory() { key: "ops" }).await?;
    let document = everything();

    let preview = client.preview(&document).await;
    assert_eq!(Monitor::query().count().await?, 0);
    assert_eq!(LogEntry::query().count().await?, 0);
    assert_eq!(
        (&preview["applied"], &preview["changed"]),
        (&json!(false), &json!(true))
    );

    let applied = client.apply(&document).await;
    assert_eq!(applied["fingerprint"], preview["fingerprint"]);
    assert_eq!(applied["applied"], true);
    assert_eq!(
        applied["summary"],
        json!({ "create": 9, "update": 0, "unchanged": 0, "prune": 0, "orphaned": 0 })
    );
    assert_eq!(applied["summary"], preview["summary"]);
    for (done, planned) in applied["items"]
        .as_array()
        .unwrap()
        .iter()
        .zip(preview["items"].as_array().unwrap())
    {
        assert_eq!(planned["id"], Value::Null);
        assert_eq!(done["id"], json!(monitor(done["key"].as_str().unwrap()).await?.id));
        assert_eq!(done["changes"], planned["changes"]);
    }

    let stored = Monitor::query().order_by(Monitor::key.asc()).get().await?;
    assert_eq!(stored[0].name, "Monitor 0");
    assert_eq!(stored[0].tags().count().await?, 2);
    assert_eq!(stored[0].notification_channels().count().await?, 1);
    let Probe::Http(probe) = &*stored[0].probe else {
        panic!("not an HTTP monitor");
    };
    assert_eq!(probe.body.as_deref(), Some(" {} "));
    let logged = LogEntry::query().count().await?;

    app.travel(1.hours());
    for _ in 0..2 {
        let again = client.apply(&document).await;
        assert_eq!((&again["changed"], &again["items"]), (&json!(false), &json!([])));
        assert_eq!(again["summary"]["unchanged"], 9);
    }

    let after = Monitor::query().order_by(Monitor::key.asc()).get().await?;
    for (before, after) in stored.iter().zip(&after) {
        assert_eq!(before.updated_at, after.updated_at, "{:?}", before.key);
        assert_eq!(before.next_check_at, after.next_check_at, "{:?}", before.key);
        assert_eq!(before.expected_at, after.expected_at, "{:?}", before.key);
    }
    assert_eq!(LogEntry::query().count().await?, logged);

    Ok(())
}

#[laravel::test]
async fn it_changes_only_what_differs_and_says_so(app: Application) -> laravel::Result<()> {
    let client = Client::new(&app).await?;
    create!(Tag::factory() { name: "Client" }).await?;
    client.apply(&document(json!([ping("one"), ping("two")]))).await;
    let (one, two) = (monitor("one").await?, monitor("two").await?);

    let mut changed = ping("one");
    changed["interval_seconds"] = json!(300);
    changed["tags"] = json!(["client", "new"]);
    changed["group"] = json!("Shops");
    let changed = document(json!([ping("two"), changed]));
    let preview = client.preview(&changed).await;
    let applied = client.apply(&changed).await;

    let expected = json!([{
        "kind": "monitor",
        "key": "one",
        "id": one.id,
        "name": "one",
        "action": "update",
        "changes": [
            { "field": "interval_seconds", "from": 60, "to": 300 },
            { "field": "group", "from": null, "to": "Shops" },
            { "field": "tags", "from": [], "to": ["Client", "new"] },
        ],
        "secrets_not_compared": [],
    }]);
    assert_eq!(preview["items"], expected);
    assert_eq!(applied["items"], expected);
    assert_eq!(monitor("one").await?.interval_seconds, 300);
    assert_eq!(monitor("two").await?.updated_at, two.updated_at);
    app.assert_database_has(
        "log_entries",
        json!({ "event": "monitor.updated", "subject_id": one.id, "actor_kind": "api_key" }),
    )
    .await;
    let entry = LogEntry::query()
        .filter(LogEntry::event.eq("configuration.applied"))
        .order_by(LogEntry::id.desc())
        .first_or_fail()
        .await?;
    assert_eq!(entry.context["scope"], "production");
    assert_eq!(
        (&entry.context["updated"], &entry.context["count"]),
        (&json!(1), &json!(1))
    );

    // What is left out goes back to the default...
    client.apply(&document(json!([ping("one"), ping("two")]))).await;
    let one = monitor("one").await?;
    assert_eq!((one.interval_seconds, one.group_id), (60, None));
    assert_eq!(one.tags().count().await?, 0);

    Ok(())
}

#[laravel::test]
async fn leaving_everything_out_gives_what_the_api_gives_a_new_monitor(app: Application) -> laravel::Result<()> {
    let client = Client::new(&app).await?;
    let probes = [
        json!({ "type": "ping", "host": "example.com" }),
        json!({ "type": "push" }),
    ];

    for (index, probe) in probes.iter().enumerate() {
        for retries in [None, Some(4)] {
            let key = format!("monitor-{index}-{}", retries.is_some());
            let mut item = json!({ "key": key, "name": "Same", "probe": probe });
            if let Some(retries) = retries {
                item["retries"] = json!(retries);
            }
            client
                .app
                .post("/api/v1/monitors")
                .token(&client.write)
                .json(&item)
                .await
                .assert_created();

            let options = json!({ "adopt": "unmanaged" });
            let preview = client.preview(&with(document(json!([item])), "options", options)).await;
            let changes = preview["items"][0]["changes"].as_array().unwrap();
            let fields: Vec<&Value> = changes.iter().map(|change| &change["field"]).collect();
            assert_eq!(fields, ["managed_by"]);
        }
    }

    Ok(())
}

#[laravel::test]
async fn defaults_fill_what_an_item_does_not_name(app: Application) -> laravel::Result<()> {
    let client = Client::new(&app).await?;
    let mut own = ping("own");
    own["interval_seconds"] = json!(120);
    own["group"] = json!(null);
    let defaults = json!({ "monitors": { "interval_seconds": 300, "group": "Shops", "paused": true } });
    client
        .apply(&with(document(json!([ping("plain"), own])), "defaults", defaults))
        .await;

    let (plain, own) = (monitor("plain").await?, monitor("own").await?);
    assert_eq!((plain.interval_seconds, own.interval_seconds), (300, 120));
    assert!(plain.group_id.is_some() && plain.paused);
    assert_eq!(own.group_id, None);

    Ok(())
}

#[laravel::test]
async fn every_problem_is_told_with_its_place(app: Application) -> laravel::Result<()> {
    let client = Client::new(&app).await?;
    let mut sent = document(json!([
        { "key": "a", "name": "", "probe": { "type": "ping" }, "interval": 5 },
        { "key": "b", "name": "b", "probe": { "type": "ping", "host": "x", "port": 1 }, "interval_seconds": "300" },
        { "key": "a b", "name": "c", "probe": { "type": "smtp" }, "retries": null },
        { "key": "d", "name": "d", "probe": { "type": "ping", "host": "x" }, "timeout_seconds": 60 },
        { "key": "e", "name": "e", "probe": { "type": "ping", "host": "x" }, "notification_channels": ["gone"] },
        { "key": "f", "name": "f", "probe": { "type": "ping", "host": "x" }, "tags": [{ "name": "x" }] },
        { "key": "f", "name": "f", "probe": { "type": "http", "url": "https://x", "headers": [{ "name": "A" }] } },
    ]));
    sent["defaults"] = json!({ "monitors": { "name": "x", "inverted": "yes" } });
    sent["options"] = json!({ "prune": "all", "force": true });
    sent["servers"] = json!([]);

    let refusal = client.refused(422, "invalid_document", &sent).await;
    let mut found = paths(&refusal);
    found.sort_unstable();
    let mut expected = vec![
        "defaults.monitors.inverted",
        "defaults.monitors.name",
        "monitors[0].interval",
        "monitors[0].name",
        "monitors[0].probe.host",
        "monitors[1].interval_seconds",
        "monitors[1].probe.port",
        "monitors[2].key",
        "monitors[2].probe.type",
        "monitors[2].retries",
        "monitors[5].tags[0]",
        "options.force",
        "options.prune",
        "servers",
    ];
    expected.sort_unstable();
    assert_eq!(found, expected);

    sent["defaults"] = json!({});
    sent["options"] = json!({});
    sent.as_object_mut().unwrap().remove("servers");
    let refusal = client.refused(422, "invalid_document", &sent).await;
    let found = paths(&refusal);
    for path in [
        "monitors[3].timeout_seconds",
        "monitors[4].notification_channels[0]",
        "monitors[6].probe.headers[0].value",
    ] {
        assert!(found.contains(&path), "{path} in {found:?}");
    }
    let error = &refusal["errors"][0];
    assert_eq!((&error["kind"], &error["key"]), (&json!("monitor"), &json!("a")));

    let twice = document(json!([ping("a"), ping("a")]));
    assert_eq!(
        paths(&client.refused(422, "invalid_document", &twice).await),
        ["monitors[1].key"]
    );
    assert_eq!(Monitor::query().count().await?, 0);

    Ok(())
}

#[laravel::test]
async fn documents_that_cannot_be_read_are_refused(app: Application) -> laravel::Result<()> {
    let client = Client::new(&app).await?;

    let refusal = client
        .refused(
            422,
            "unsupported_version",
            &with(document(json!([])), "version", json!(2)),
        )
        .await;
    assert_eq!(refusal["supported"], json!([1]));

    client.refused(422, "invalid_document", &json!([])).await;
    let nothing = client.app.post(APPLY).token(&client.write).await;
    nothing.assert_status(422).assert_json_path("code", "invalid_document");
    let refusal = client
        .refused(422, "invalid_document", &json!({ "monitors": [] }))
        .await;
    assert_eq!(paths(&refusal), ["version", "managed_by"]);
    let services = with(document(json!([])), "services", json!([]));
    assert_eq!(
        paths(&client.refused(422, "invalid_document", &services).await),
        ["services"]
    );

    let many: Vec<Value> = (0..5001).map(|index| ping(&format!("m{index}"))).collect();
    client.refused(422, "too_large", &document(json!(many))).await;

    client
        .send(APPLY, &client.read, &document(json!([])))
        .await
        .assert_forbidden();

    Ok(())
}

#[laravel::test]
async fn channels_are_named_by_key_and_alerting_all_is_the_default(app: Application) -> laravel::Result<()> {
    let client = Client::new(&app).await?;
    let ops = create!(NotificationChannel::factory() { key: "ops" }).await?;
    let choosing = |channels: Value| {
        let mut item = ping("shop");
        item["notification_channels"] = channels;
        document(json!([item]))
    };

    client.apply(&document(json!([ping("shop")]))).await;
    assert!(monitor("shop").await?.alert_all_channels);

    let applied = client.apply(&choosing(json!(["ops"]))).await;
    assert_eq!(
        applied["items"][0]["changes"],
        json!([
            { "field": "alert_all_channels", "from": true, "to": false },
            { "field": "notification_channels", "from": [], "to": ["ops"] },
        ])
    );
    assert_eq!(
        monitor("shop").await?.notification_channels().first_or_fail().await?.id,
        ops.id
    );

    client.apply(&choosing(json!([]))).await;
    let shop = monitor("shop").await?;
    assert_eq!(
        (shop.alert_all_channels, shop.notification_channels().count().await?),
        (false, 0)
    );

    let mut both = ping("shop");
    both["alert_all_channels"] = json!(true);
    both["notification_channels"] = json!(["ops"]);
    let refusal = client.refused(422, "invalid_document", &document(json!([both]))).await;
    assert_eq!(paths(&refusal), ["monitors[0].alert_all_channels"]);

    Ok(())
}

#[laravel::test]
async fn a_read_key_learns_nothing_about_a_secret(app: Application) -> laravel::Result<()> {
    let client = Client::new(&app).await?;
    let login = |password: Value| json!({ "type": "basic", "username": "me", "password": password });
    let sent = |password: Value, header: &str| {
        let mut item = http("shop", login(password));
        item["probe"]["headers"] = json!([{ "name": "X-Key", "value": header }]);
        document(json!([item]))
    };
    client.apply(&sent(json!("right"), "right")).await;

    let answer = async |document: &Value| {
        client
            .send(PREVIEW, &client.read, document)
            .await
            .assert_ok()
            .text()
            .to_owned()
    };
    let right = answer(&sent(json!("right"), "right")).await;
    for (password, header) in [
        (json!("wrong"), "right"),
        (json!("right"), "wrong"),
        (json!(null), "right"),
        (json!({ "$secret": "unknown" }), "wrong"),
    ] {
        assert_eq!(answer(&sent(password, header)).await, right);
    }
    let right: Value = serde_json::from_str(&right)?;
    assert_eq!(right["changed"], false);
    assert_eq!(right["items"][0]["action"], "unchanged");
    assert_eq!(
        right["items"][0]["secrets_not_compared"],
        json!(["probe.headers[0].value", "probe.auth.password"])
    );
    assert_eq!(right["warnings"][0]["code"], "secrets_not_compared");

    // A write key could read them from what is sent, so it is told...
    let wrong = sent(json!("wrong"), "right");
    let preview = client.preview(&wrong).await;
    assert_eq!(
        preview["items"][0]["changes"],
        json!([{ "field": "probe.auth.password", "secret": true }])
    );
    assert_eq!(preview["fingerprint"], right["fingerprint"]);
    assert_eq!(preview["warnings"], json!([]));

    // The same goes for a monitor whose login the document changes in another way as well...
    let elsewhere = |password: &str| {
        let mut document = sent(json!(password), "right");
        document["monitors"][0]["probe"]["url"] = json!("https://other.example.com");
        document
    };
    assert_eq!(answer(&elsewhere("right")).await, answer(&elsewhere("wrong")).await);

    Ok(())
}

#[laravel::test]
async fn a_read_key_and_a_write_key_come_to_the_same_fingerprint(app: Application) -> laravel::Result<()> {
    let client = Client::new(&app).await?;
    let bearer = |token: &str| json!({ "type": "bearer", "token": token });
    client
        .apply(&document(json!([http("a", bearer("one")), ping("b")])))
        .await;

    let mut renamed = ping("b");
    renamed["name"] = json!("New");
    let sent = document(json!([http("a", bearer("two")), renamed, http("c", bearer("three"))]));
    let read = client.send(PREVIEW, &client.read, &sent).await.assert_ok().json();

    let mut agreed = with(sent, "options", json!({ "expect": read["fingerprint"] }));
    agreed["monitors"].as_array_mut().unwrap().reverse();
    let applied = client.apply(&agreed).await;
    assert_eq!(applied["summary"]["update"], 2);
    assert_eq!(applied["summary"]["create"], 1);

    Ok(())
}

#[laravel::test]
async fn secrets_that_are_left_out_stay_while_they_go_to_the_same_place(app: Application) -> laravel::Result<()> {
    let client = Client::new(&app).await?;
    let password = async || {
        let Probe::Http(probe) = (*monitor("shop").await?.probe).clone() else {
            panic!("not an HTTP monitor");
        };

        Ok::<_, laravel::Error>(match probe.auth {
            Some(HttpAuth::Basic { password, .. }) => password,
            _ => None,
        })
    };
    let login = |auth: Value| document(json!([http("shop", auth)]));
    client
        .apply(&login(
            json!({ "type": "basic", "username": "me", "password": "secret" }),
        ))
        .await;

    let without = login(json!({ "type": "basic", "username": "me" }));
    assert_eq!(client.apply(&without).await["changed"], false);
    assert_eq!(password().await?.as_deref(), Some("secret"));

    let mut elsewhere = without.clone();
    elsewhere["monitors"][0]["probe"]["url"] = json!("https://other.example.com");
    let other_user = login(json!({ "type": "basic", "username": "you" }));
    for document in [&elsewhere, &other_user] {
        let refusal = client.refused(422, "invalid_document", document).await;
        assert_eq!(paths(&refusal), ["monitors[0].probe.auth.password"]);
    }

    let unknown = login(json!({ "type": "basic", "username": "me", "password": { "$secret": "unknown" } }));
    let preview = client.preview(&unknown).await;
    assert_eq!(preview["changed"], false);
    assert_eq!(
        preview["items"][0]["secrets_not_compared"],
        json!(["probe.auth.password"])
    );
    client
        .send(APPLY, &client.write, &unknown)
        .await
        .assert_status(422)
        .assert_json_path("code", "secret_unknown")
        .assert_json_path("errors.0.path", "monitors[0].probe.auth.password");

    client
        .apply(&login(json!({ "type": "basic", "username": "me", "password": null })))
        .await;
    assert_eq!(password().await?, None);

    // A new monitor has nothing to keep...
    let new = document(json!([http("new", json!({ "type": "bearer" }))]));
    let refusal = client.refused(422, "invalid_document", &new).await;
    assert_eq!(paths(&refusal), ["monitors[0].probe.auth.token"]);

    Ok(())
}

#[laravel::test]
async fn a_value_sent_for_a_secret_is_never_repeated(app: Application) -> laravel::Result<()> {
    let client = Client::new(&app).await?;
    let mut item = http("shop", json!({ "type": "bearer", "token": "hush-1", "tokn": "hush-2" }));
    item["probe"]["headers"] = json!([{ "name": "X Key", "value": "hush-3" }, { "name": "X", "value": ["hush-4"] }]);
    let refused = client.send(APPLY, &client.write, &document(json!([item]))).await;
    assert!(!refused.assert_status(422).text().contains("hush"));

    let created = document(json!([http("shop", json!({ "type": "bearer", "token": "hush" }))]));
    for path in [PREVIEW, APPLY] {
        let answer = client.send(path, &client.write, &created).await;
        assert!(!answer.assert_ok().text().contains("hush"));
    }

    Ok(())
}

#[laravel::test]
async fn what_something_else_keeps_is_only_taken_over_when_asked(app: Application) -> laravel::Result<()> {
    let client = Client::new(&app).await?;
    let theirs = ManagedBy {
        tool: "terraform".to_owned(),
        scope: None,
    };
    let free = create!(Monitor::factory() { key: "free" }).await?;
    create!(CheckResult::factory() { monitor_id: free.id }).await?;
    let taken = create!(Monitor::factory() { key: "taken", managed_by: theirs }).await?;
    let adopting = |key: &str, adopt: &str| with(document(json!([ping(key)])), "options", json!({ "adopt": adopt }));

    for (key, adopt) in [("free", "none"), ("taken", "none"), ("taken", "unmanaged")] {
        let refusal = client.refused(409, "owned_by_other", &adopting(key, adopt)).await;
        assert_eq!(refusal["errors"][0]["code"], "owned_by_other");
        assert_eq!(paths(&refusal), ["monitors[0].key"]);
    }

    let applied = client.apply(&adopting("free", "unmanaged")).await;
    assert_eq!(applied["items"][0]["id"], json!(free.id));
    let fields: Vec<&Value> = applied["items"][0]["changes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|change| &change["field"])
        .collect();
    assert!(fields.contains(&&json!("managed_by")) && !fields.contains(&&json!("key")));
    assert_eq!(monitor("free").await?.check_results().count().await?, 1);

    client.apply(&adopting("taken", "any")).await;
    assert_eq!(monitor("taken").await?.id, taken.id);
    assert_eq!(monitor("taken").await?.managed_by, Some(ours()));

    Ok(())
}

#[laravel::test]
async fn a_record_without_a_key_is_adopted_by_its_id(app: Application) -> laravel::Result<()> {
    let client = Client::new(&app).await?;
    let nameless = Monitor::factory().create().await?;
    let adopting = |key: &str, id: &str| {
        let mut item = ping(key);
        item["adopt_id"] = json!(id);
        with(document(json!([item])), "options", json!({ "adopt": "unmanaged" }))
    };
    let id = nameless.id.to_string();

    let unknown = adopting("shop", "01a23667-f4a3-79b4-9c4d-36eaba60ccf6");
    client.refused(409, "adopt_conflict", &unknown).await;

    let applied = client.apply(&adopting("shop", &id)).await;
    assert_eq!(monitor("shop").await?.id, nameless.id);
    let has_key = |change: &Value| *change == json!({ "field": "key", "from": null, "to": "shop" });
    assert!(applied["items"][0]["changes"].as_array().unwrap().iter().any(has_key));
    assert_eq!(client.apply(&adopting("shop", &id)).await["changed"], false);

    // One of this configuration gets another key without being asked twice...
    client.apply(&adopting("webshop", &id)).await;
    assert_eq!(monitor("webshop").await?.id, nameless.id);

    client.apply(&document(json!([ping("webshop"), ping("other")]))).await;
    client.refused(409, "adopt_conflict", &adopting("other", &id)).await;

    Ok(())
}

fn pruning(monitors: Value, options: Value) -> Value {
    with(document(monitors), "options", options)
}

#[laravel::test]
async fn what_is_no_longer_named_is_only_told_unless_asked(app: Application) -> laravel::Result<()> {
    let client = Client::new(&app).await?;
    client.apply(&document(json!([ping("a"), ping("b")]))).await;
    create!(Monitor::factory() { key: "elsewhere" }).await?;

    let applied = client.apply(&document(json!([ping("a")]))).await;
    assert_eq!(applied["changed"], false);
    assert_eq!(applied["summary"]["orphaned"], 1);
    assert_eq!(applied["items"][0]["action"], "orphaned");

    // A kind that is not in the document is not looked into any further...
    let mut silent = document(json!([]));
    silent.as_object_mut().unwrap().remove("monitors");
    silent["options"] = json!({ "prune": "delete" });
    let applied = client.apply(&silent).await;
    assert_eq!(
        (&applied["changed"], &applied["summary"]["orphaned"]),
        (&json!(false), &json!(2))
    );

    let applied = client
        .apply(&pruning(json!([ping("a")]), json!({ "prune": "delete" })))
        .await;
    assert_eq!(applied["items"][0]["action"], "delete");
    assert_eq!(applied["summary"]["prune"], 1);
    assert_eq!(Monitor::query().count().await?, 2);
    app.assert_database_has(
        "log_entries",
        json!({ "event": "monitor.deleted", "subject_name": "b" }),
    )
    .await;

    Ok(())
}

#[laravel::test]
async fn a_monitor_that_was_switched_off_comes_back_with_the_document(app: Application) -> laravel::Result<()> {
    let client = Client::new(&app).await?;
    let all = document(json!([ping("a"), ping("b"), ping("c")]));
    let only_a = pruning(json!([ping("a")]), json!({ "prune": "pause" }));
    client.apply(&all).await;
    let mut by_hand = monitor("c").await?;
    update!(by_hand { paused: true }).await?;

    let applied = client.apply(&only_a).await;
    let actions: Vec<(&Value, &Value)> = applied["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| (&item["key"], &item["action"]))
        .collect();
    assert_eq!(
        actions,
        [(&json!("b"), &json!("pause")), (&json!("c"), &json!("orphaned"))]
    );
    let b = monitor("b").await?;
    assert!(b.paused && b.pruned_at.is_some());

    let again = client
        .apply(&pruning(
            json!([ping("a")]),
            json!({ "prune": "pause", "max_prunes": 0 }),
        ))
        .await;
    assert_eq!(again["changed"], false);
    assert_eq!(again["items"][0]["action"], "pruned_before");
    assert_eq!(monitor("b").await?.updated_at, b.updated_at);

    let back = client.apply(&all).await;
    assert_eq!(
        back["items"][0]["changes"],
        json!([{ "field": "paused", "from": true, "to": false }])
    );
    let (b, c) = (monitor("b").await?, monitor("c").await?);
    assert_eq!((b.paused, b.pruned_at), (false, None));
    assert!(c.paused);

    // The document can also want it off, and then that is why it is...
    client.apply(&only_a).await;
    let mut off = ping("b");
    off["paused"] = json!(true);
    let wanted_off = document(json!([ping("a"), off, ping("c")]));
    let applied = client.apply(&wanted_off).await;
    assert_eq!(
        applied["items"][0]["changes"],
        json!([{ "field": "pruned", "from": true, "to": false }])
    );
    assert_eq!(client.apply(&wanted_off).await["changed"], false);
    assert_eq!(client.apply(&all).await["changed"], false);

    // Someone who resumes one and pauses it again has decided for themselves...
    client
        .apply(&pruning(json!([ping("a"), ping("c")]), json!({ "prune": "pause" })))
        .await;
    let id = monitor("b").await?.id;
    monitors::resume(&[id]).await?;
    monitors::pause(&[id]).await?;
    assert_eq!(client.apply(&all).await["changed"], false);

    Ok(())
}

#[laravel::test]
async fn clearing_up_has_limits(app: Application) -> laravel::Result<()> {
    let client = Client::new(&app).await?;
    client.apply(&document(json!([ping("a"), ping("b"), ping("c")]))).await;

    let two = pruning(json!([ping("a")]), json!({ "prune": "pause", "max_prunes": 1 }));
    client.refused(409, "too_many_prunes", &two).await;

    client
        .refused(409, "empty_kind", &pruning(json!([]), json!({ "prune": "delete" })))
        .await;
    assert_eq!(Monitor::query().filter(Monitor::paused.eq(false)).count().await?, 3);

    let options = json!({ "prune": "delete", "allow_empty": ["monitors"] });
    client.apply(&pruning(json!([]), options)).await;
    assert_eq!(Monitor::query().count().await?, 0);

    Ok(())
}

#[laravel::test]
async fn a_monitor_that_something_else_uses_is_not_deleted(app: Application) -> laravel::Result<()> {
    let client = Client::new(&app).await?;
    let keys = ["page", "service", "window", "past"];
    client.apply(&document(keys.map(ping).to_vec().into())).await;

    create!(StatusPage::factory() { name: "Status" })
        .await?
        .monitors()
        .attach(&monitor("page").await?)
        .await?;
    let id = monitor("service").await?.id;
    let role = json!({ "kind": "frontend", "monitors": [{ "id": id }] });
    app.post("/api/v1/services")
        .token(&client.write)
        .json(json!({ "name": "Shop", "roles": [role] }))
        .await
        .assert_created();
    for (key, ends_in) in [("window", 1), ("past", -1)] {
        let window = create!(MaintenanceWindow::factory() {
            starts_at: laravel::now() - 2.hours(),
            ends_at: laravel::now() + ends_in.hours(),
        })
        .await?;
        window.monitors().attach(&monitor(key).await?).await?;
    }

    let options = json!({ "prune": "delete", "allow_empty": ["monitors"] });
    let applied = client.apply(&pruning(json!([]), options)).await;
    let kept: Vec<&Value> = applied["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| item["action"] == "keep" && item["reason"] == "still_used")
        .map(|item| &item["key"])
        .collect();
    assert_eq!(kept, ["page", "service", "window"]);
    assert_eq!(applied["warnings"].as_array().unwrap().len(), 3);
    assert_eq!(Monitor::query().count().await?, 3);
    assert_eq!(Service::query().count().await?, 1);

    Ok(())
}

#[laravel::test]
async fn it_only_does_what_was_agreed_to(app: Application) -> laravel::Result<()> {
    let client = Client::new(&app).await?;
    let sent = document(json!([ping("a"), ping("b")]));
    let agreed = client.preview(&sent).await["fingerprint"].clone();
    let expecting = with(sent.clone(), "options", json!({ "expect": agreed }));

    client.apply(&document(json!([ping("a")]))).await;
    let refusal = client
        .send(APPLY, &client.write, &expecting)
        .await
        .assert_status(409)
        .assert_json_path("code", "plan_changed")
        .json();
    assert_eq!(refusal["fingerprint"], client.preview(&sent).await["fingerprint"]);
    assert_eq!(Monitor::query().count().await?, 1);

    // Sending it again after the answer got lost is fine, though the plan is another one by now...
    client.apply(&sent).await;
    let again = client.apply(&expecting).await;
    assert_eq!(again["changed"], false);

    Ok(())
}

#[laravel::test]
async fn names_find_labels_whatever_their_case_and_make_each_new_one_once(app: Application) -> laravel::Result<()> {
    let client = Client::new(&app).await?;
    let shops = create!(MonitorGroup::factory() { name: "Shops" }).await?;
    let labelled = |key: &str, group: &str, tag: &str| {
        let mut item = ping(key);
        item["group"] = json!(group);
        item["tags"] = json!([tag]);
        item
    };
    let sent = document(json!([
        labelled("a", "shops", "Web"),
        labelled("b", "Offices", "WEB"),
        labelled("c", "OFFICES", "web"),
    ]));

    client.apply(&sent).await;
    assert_eq!(monitor("a").await?.group_id, Some(shops.id));
    assert_eq!(MonitorGroup::query().count().await?, 2);
    assert_eq!(Tag::query().count().await?, 1);
    assert_eq!(client.apply(&sent).await["changed"], false);

    Ok(())
}

#[laravel::test]
async fn comparing_takes_as_many_queries_for_one_monitor_as_for_many(app: Application) -> laravel::Result<()> {
    let client = Client::new(&app).await?;
    let many = |count: usize| {
        let items: Vec<Value> = (0..count).map(|index| ping(&format!("m{index}"))).collect();
        pruning(json!(items), json!({ "prune": "delete", "max_prunes": 5000 }))
    };
    client.apply(&many(60)).await;

    let seen = Arc::new(AtomicUsize::new(0));
    let counter = seen.clone();
    db::listen(move |_| {
        counter.fetch_add(1, Ordering::Relaxed);
    });
    let mut counts = Vec::new();
    for count in [1, 60] {
        seen.store(0, Ordering::Relaxed);
        client.preview(&many(count)).await;
        counts.push(seen.load(Ordering::Relaxed));
    }

    assert!(counts[0] > 0);
    assert_eq!(counts[0], counts[1]);

    Ok(())
}

#[laravel::test]
async fn many_monitors_are_let_go_at_once_and_deleted_by_the_worker(app: Application) -> laravel::Result<()> {
    let queue = queue::fake();
    let client = Client::new(&app).await?;
    let keys: Vec<String> = (0..12).map(|index| format!("m{index:02}")).collect();
    let all: Vec<Value> = keys.iter().map(|key| ping(key)).collect();
    client.apply(&document(json!(all))).await;
    let ids: Vec<Uuid> = Monitor::query().order_by(Monitor::key.asc()).pluck(Monitor::id).await?;
    // Work that is over does not count as using a monitor, and is where a deleted one would leave as well...
    let past = create!(MaintenanceWindow::factory() {
        starts_at: laravel::now() - 2.hours(),
        ends_at: laravel::now() - 1.hours(),
    })
    .await?;
    past.monitors().attach([ids[1], ids[2]]).await?;

    let one = pruning(json!([ping("m00")]), json!({ "prune": "delete" }));
    let preview = client.preview(&one).await;
    let applied = client.apply(&one).await;
    assert_eq!(applied["items"], preview["items"]);
    assert_eq!(applied["summary"]["prune"], 11);
    let items = applied["items"].as_array().unwrap();
    assert!(
        items
            .iter()
            .all(|item| item["action"] == "delete" && item["queued"] == true)
    );

    let doomed = Monitor::query().filter(Monitor::deleting.eq(true)).get().await?;
    assert_eq!(doomed.len(), 11);
    assert!(
        doomed
            .iter()
            .all(|monitor| monitor.paused && monitor.key.is_none() && monitor.managed_by.is_none())
    );
    assert_eq!(past.monitors().count().await?, 0);
    queue.assert_pushed_where::<DeleteMonitors>(|job| job.monitor_ids.len() == 11);

    // The next run has nothing to do with them, and a key that returns is of a new monitor...
    let again = client.apply(&one).await;
    assert_eq!((&again["changed"], &again["items"]), (&json!(false), &json!([])));
    let back = client.apply(&document(json!([ping("m00"), ping("m01")]))).await;
    assert_eq!(back["summary"]["create"], 1);
    assert_ne!(monitor("m01").await?.id, ids[1]);

    drop(queue);
    DeleteMonitors {
        monitor_ids: ids[1..].to_vec(),
    }
    .dispatch_sync()
    .await?;
    assert_eq!(Monitor::query().count().await?, 2);

    Ok(())
}

#[laravel::test]
async fn a_few_monitors_are_gone_with_the_answer(app: Application) -> laravel::Result<()> {
    let client = Client::new(&app).await?;
    client.apply(&document(json!([ping("a"), ping("b")]))).await;

    let applied = client
        .apply(&pruning(json!([ping("a")]), json!({ "prune": "delete" })))
        .await;
    assert_eq!(applied["items"][0].get("queued"), None);
    assert_eq!(Monitor::query().count().await?, 1);

    Ok(())
}

#[laravel::test]
async fn a_body_that_never_gets_read_is_refused_with_a_code_too(app: Application) -> laravel::Result<()> {
    let client = Client::new(&app).await?;
    let large = with(document(json!([])), "servers", json!("x".repeat(11 * 1024 * 1024)));

    for path in [PREVIEW, APPLY] {
        app.post(path)
            .token(&client.write)
            .header("content-type", "application/json")
            .body("{ \"version\": 1,")
            .await
            .assert_status(400)
            .assert_json_path("code", "invalid_document");
        client
            .send(path, &client.write, &large)
            .await
            .assert_status(413)
            .assert_json_path("code", "too_large");
    }
    app.post("/api/v1/monitors")
        .token(&client.write)
        .header("content-type", "application/json")
        .body("{")
        .await
        .assert_status(400)
        .assert_json_missing_path("code");

    Ok(())
}

#[laravel::test]
async fn a_value_of_the_wrong_type_has_a_code_and_a_wrong_default_is_told_once(
    app: Application,
) -> laravel::Result<()> {
    let client = Client::new(&app).await?;
    let mut sent = document(json!([
        ping("a"),
        { "key": "b", "name": "b", "probe": { "type": "push" } },
        { "key": "c", "name": 5, "probe": "ping", "tags": "x", "inverted": "yes", "retries": 99, "interval_seconds": 60 },
    ]));
    sent["defaults"] = json!({ "monitors": { "interval_seconds": "300" } });
    let refusal = client.refused(422, "invalid_document", &sent).await;
    let mut found: Vec<(&str, &Value)> = refusal["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|error| (error["path"].as_str().unwrap(), &error["code"]))
        .collect();
    found.sort_by_key(|(path, _)| *path);
    let wrong = json!("wrong_type");
    assert_eq!(
        found,
        [
            ("defaults.monitors.interval_seconds", &wrong),
            ("monitors[2].inverted", &wrong),
            ("monitors[2].name", &wrong),
            ("monitors[2].probe", &wrong),
            ("monitors[2].retries", &Value::Null),
            ("monitors[2].tags", &wrong),
        ]
    );

    sent["defaults"] = json!({ "monitors": { "interval_seconds": 5 } });
    let refusal = client.refused(422, "invalid_document", &sent).await;
    let about_default = |path: &&str| path.starts_with("defaults");
    assert_eq!(paths(&refusal).into_iter().filter(about_default).count(), 1);

    Ok(())
}
