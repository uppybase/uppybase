//! The services of a configuration that is sent as a whole.

mod support;

use app::models::{Monitor, Service, ServiceDependency, ServiceRole, ServiceRoleMember, StatusPage};
use laravel::model::{create, update};
use laravel::str::Uuid;
use laravel::testing::prelude::*;
use serde_json::Value;
use support::{Client, actions, changes, document, paths, ping};

async fn service(key: &str) -> laravel::Result<Service> {
    Service::query().filter(Service::key.eq(key)).first_or_fail().await
}

async fn role_ids(key: &str) -> laravel::Result<Vec<(String, Uuid)>> {
    let roles = service(key)
        .await?
        .roles()
        .order_by(ServiceRole::position.asc())
        .get()
        .await?;

    Ok(roles.into_iter().map(|role| (role.name, role.id)).collect())
}

fn with_services(services: Value) -> Value {
    let monitors: Vec<Value> = ["web", "db-1", "db-2", "db-3", "cdn"].map(ping).to_vec();

    document(json!({ "monitors": monitors, "services": services }))
}

/// A service with one role for each of these monitors.
fn simple(key: &str, monitors: &[&str], needs: &[&str]) -> Value {
    let roles: Vec<Value> = monitors
        .iter()
        .map(|monitor| json!({ "kind": "other", "name": monitor, "monitors": [{ "key": monitor }] }))
        .collect();
    let needs: Vec<Value> = needs.iter().map(|key| json!({ "key": key })).collect();

    json!({ "key": key, "name": key, "roles": roles, "depends_on": needs })
}

fn shop() -> Value {
    json!({
        "key": "shop", "name": "Shop", "group": "Example", "muted": true,
        "roles": [
            { "kind": "front_door", "monitors": [{ "key": "web", "primary": true }] },
            { "kind": "database", "name": "Orders", "monitors": [{ "key": "db-1" }, { "key": "db-2" }, { "key": "db-3" }] },
            { "kind": "database", "name": "Reports", "impact": "supporting", "requirement": "custom", "min_up": 1,
              "external": true, "monitors": [{ "key": "db-3" }] },
        ],
        "depends_on": [{ "key": "hosting", "impact": "supporting" }],
    })
}

#[laravel::test]
async fn a_service_is_made_with_what_the_same_document_makes(app: Application) -> laravel::Result<()> {
    let client = Client::new(&app).await?;
    // The one that is needed comes after the one that needs it...
    let both = with_services(json!([shop(), simple("hosting", &["cdn"], &[])]));

    let applied = client.settle(&both).await;
    assert_eq!(applied["summary"]["create"], 7);
    let roles = &changes(&applied, "shop").as_array().unwrap()[2];
    assert_eq!(roles["field"], "roles");
    assert_eq!(
        roles["to"][1],
        json!({
            "kind": "database", "name": "Orders", "impact": "critical", "requirement": "quorum", "min_up": null, "external": false,
            "monitors": [
                { "key": "db-1", "primary": false }, { "key": "db-2", "primary": false }, { "key": "db-3", "primary": false },
            ],
        })
    );
    assert!(changes(&applied, "shop").as_array().unwrap().contains(&json!(
        { "field": "depends_on", "from": null, "to": [{ "key": "hosting", "impact": "supporting" }] }
    )));

    let shop = service("shop").await?;
    assert!(shop.muted_at.is_some() && shop.group_id.is_some());
    assert_eq!(shop.roles().count().await?, 3);
    assert_eq!(
        ServiceRoleMember::query()
            .filter(ServiceRoleMember::is_primary.eq(true))
            .count()
            .await?,
        1
    );
    let need = ServiceDependency::query().first_or_fail().await?;
    assert_eq!(
        (need.service_id, need.depends_on_service_id),
        (shop.id, service("hosting").await?.id)
    );
    app.assert_database_has(
        "log_entries",
        json!({ "event": "service.created", "subject_name": "Shop" }),
    )
    .await;

    Ok(())
}

#[laravel::test]
async fn roles_are_found_by_kind_and_name_and_keep_their_id(app: Application) -> laravel::Result<()> {
    let client = Client::new(&app).await?;
    let hosting = simple("hosting", &["cdn"], &[]);
    client.apply(&with_services(json!([shop(), hosting]))).await;
    let before = role_ids("shop").await?;

    let mut other = shop();
    let roles = other["roles"].as_array_mut().unwrap();
    roles.swap(1, 2);
    roles[2]["monitors"] = json!([{ "key": "db-2" }]);
    roles[0]["name"] = json!("Entrance");
    roles[0]["monitors"] = json!([{ "key": "web" }]);
    other.as_object_mut().unwrap().remove("muted");
    other.as_object_mut().unwrap().remove("depends_on");
    let applied = client.settle(&with_services(json!([other, hosting]))).await;
    assert_eq!(actions(&applied), [("shop", "update")]);
    let fields: Vec<&Value> = changes(&applied, "shop")
        .as_array()
        .unwrap()
        .iter()
        .map(|it| &it["field"])
        .collect();
    assert_eq!(fields, ["roles", "depends_on"]);

    let after = role_ids("shop").await?;
    let names: Vec<&str> = after.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["Entrance", "Reports", "Orders"]);
    let id_of = |roles: &[(String, Uuid)], name: &str| roles.iter().find(|role| role.0 == name).map(|role| role.1);
    assert_eq!(id_of(&after, "Orders"), id_of(&before, "Orders"));
    assert_eq!(id_of(&after, "Reports"), id_of(&before, "Reports"));
    assert_ne!(id_of(&after, "Entrance"), id_of(&before, "Front door"));
    // Whether it is muted is up to people unless the document says so...
    assert!(service("shop").await?.muted_at.is_some());

    Ok(())
}

#[laravel::test]
async fn a_circle_of_services_is_refused_and_trading_places_is_not(app: Application) -> laravel::Result<()> {
    let client = Client::new(&app).await?;
    let of = |a: &[&str], b: &[&str]| with_services(json!([simple("a", &["web"], a), simple("b", &["cdn"], b)]));
    client.settle(&of(&["b"], &[])).await;
    client.settle(&of(&[], &["a"])).await;

    let refusal = client.refused(422, "invalid_document", &of(&["b"], &["a"])).await;
    assert_eq!(paths(&refusal), ["services[0].depends_on", "services[1].depends_on"]);

    // A circle through a service that the document only mentions counts as well...
    let outside = create!(Service::factory() { name: "outside", key: "outside" }).await?;
    create!(ServiceDependency {
        service_id: outside.id,
        depends_on_service_id: service("a").await?.id,
        impact: app::models::Impact::Critical,
    })
    .await?;
    let refusal = client
        .refused(422, "invalid_document", &of(&["outside"], &["b", "a", "a", "x"]))
        .await;
    assert_eq!(
        paths(&refusal),
        [
            "services[1].depends_on[0].key",
            "services[1].depends_on[2].key",
            "services[1].depends_on[3].key",
            "services[0].depends_on",
        ]
    );

    Ok(())
}

#[laravel::test]
async fn a_name_or_monitor_that_is_taken_is_told_with_what_has_it(app: Application) -> laravel::Result<()> {
    let client = Client::new(&app).await?;
    client
        .apply(&with_services(json!([
            simple("a", &["web"], &[]),
            simple("b", &["cdn"], &[])
        ])))
        .await;

    // Trading takes two runs, as neither can go first...
    let mut a = simple("a", &["cdn"], &[]);
    let mut b = simple("b", &["web"], &[]);
    (a["name"], b["name"]) = (json!("B"), json!("a"));
    let refusal = client.refused(409, "conflict", &with_services(json!([a, b]))).await;
    assert_eq!(
        paths(&refusal),
        [
            "services[0].name",
            "services[0].roles[0].monitors[0].key",
            "services[1].name",
            "services[1].roles[0].monitors[0].key",
        ]
    );
    assert_eq!(
        refusal["errors"][1]["message"],
        "The monitor cdn is part of the service \"b\" already. To move it, take it out in one run and add it in the next."
    );

    // Within a document there is nobody else to blame...
    let twice = with_services(
        json!([simple("x", &["db-1"], &[]), { "key": "y", "name": "X", "roles": [
        { "kind": "database", "monitors": [{ "key": "db-1" }] },
        { "kind": "database", "monitors": [] },
        { "kind": "cache", "monitors": [{ "key": "db-2" }, { "key": "db-2" }], "requirement": "custom", "min_up": 3 },
    ] }]),
    );
    let refusal = client.refused(422, "invalid_document", &twice).await;
    assert_eq!(
        paths(&refusal),
        [
            "services[1].name",
            "services[1].roles[0].monitors[0].key",
            "services[1].roles[1].monitors",
            "services[1].roles[2].monitors",
        ]
    );

    Ok(())
}

#[laravel::test]
async fn a_service_is_deleted_unless_something_else_shows_it(app: Application) -> laravel::Result<()> {
    let client = Client::new(&app).await?;
    let all = json!([
        simple("a", &["web"], &[]),
        simple("b", &["cdn"], &["c"]),
        simple("c", &["db-1"], &[]),
        simple("d", &["db-2"], &[])
    ]);
    client.apply(&with_services(all)).await;
    let page = StatusPage::factory().create().await?;
    create!(app::models::PageService {
        status_page_id: page.id,
        service_id: service("b").await?.id,
        position: 0
    })
    .await?;
    let only_a = |prune: &str| {
        let mut document = with_services(json!([simple("a", &["web"], &[])]));
        document["options"] = json!({ "prune": prune });
        document
    };

    // There is no way to switch a service off, so that only tells...
    let applied = client.apply(&only_a("pause")).await;
    assert_eq!(applied["changed"], false);
    assert_eq!(
        actions(&applied),
        [("b", "orphaned"), ("c", "orphaned"), ("d", "orphaned")]
    );

    let applied = client.apply(&only_a("delete")).await;
    assert_eq!(actions(&applied), [("b", "keep"), ("c", "keep"), ("d", "delete")]);
    assert_eq!(
        applied["warnings"][1]["message"],
        "c was not deleted, as it is still used by the service \"b\"."
    );
    assert_eq!(Service::query().count().await?, 3);

    // A monitor goes along with the services that go...
    let mut nothing = document(json!({ "monitors": [], "services": [] }));
    nothing["options"] = json!({ "prune": "delete", "allow_empty": ["monitors", "services"] });
    page.delete().await?;
    let applied = client.apply(&nothing).await;
    assert_eq!(applied["summary"]["prune"], 8);
    assert_eq!(
        (Service::query().count().await?, Monitor::query().count().await?),
        (0, 0)
    );

    Ok(())
}

#[laravel::test]
async fn a_service_with_the_same_name_in_the_database_can_be_adopted(app: Application) -> laravel::Result<()> {
    let client = Client::new(&app).await?;
    let web = create!(Monitor::factory() { key: "web", name: "web" }).await?;
    let mine = create!(Service::factory() { name: "Shop" }).await?;
    let role = create!(ServiceRole::factory() { service_id: mine.id, name: "web" }).await?;
    create!(ServiceRoleMember {
        service_role_id: role.id,
        monitor_id: web.id
    })
    .await?;
    // Positions with a hole, as an earlier version could leave them...
    update!(ServiceRole::query().filter(ServiceRole::id.eq(role.id)) { position: 4 }).await?;

    let mut item = simple("shop", &["web"], &[]);
    item["name"] = json!("Shop");
    let mut adopting = document(json!({ "services": [item] }));
    client.refused(409, "conflict", &adopting).await;

    adopting["services"][0]["adopt_id"] = json!(mine.id);
    adopting["options"] = json!({ "adopt": "unmanaged" });
    let applied = client.settle(&adopting).await;
    let fields: Vec<&Value> = changes(&applied, "shop")
        .as_array()
        .unwrap()
        .iter()
        .map(|it| &it["field"])
        .collect();
    assert_eq!(fields, ["key", "managed_by"]);
    assert_eq!(service("shop").await?.id, mine.id);

    Ok(())
}
