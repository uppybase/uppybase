use std::collections::HashMap;

use app::actions::services::{self, Link, Reading};
use app::models::{Impact, Monitor, MonitorStatus, Service, ServiceRole, ServiceRoleMember, ServiceStatus, User};
use laravel::model::create;
use laravel::str::Uuid;
use laravel::testing::prelude::*;

fn link(service: Uuid, depends_on: Uuid, impact: Impact) -> Link {
    Link {
        service,
        depends_on,
        impact,
    }
}

/// A service with one role, played by one monitor in the given state.
async fn service(name: &str, status: MonitorStatus) -> laravel::Result<Service> {
    let monitor = create!(Monitor::factory() { name: format!("{name} monitor"), status }).await?;
    let service = create!(Service::factory() { name }).await?;
    let role = create!(ServiceRole::factory() { service_id: service.id }).await?;
    create!(ServiceRoleMember {
        service_role_id: role.id,
        monitor_id: monitor.id
    })
    .await?;

    Ok(service)
}

async fn monitor_of(service: &Service) -> laravel::Result<Uuid> {
    Ok(services::monitor_ids(service).await?[0])
}

#[test]
fn an_outage_travels_down_the_chain_and_names_where_it_started() {
    let [storage, database, webshop, blog] = [(); 4].map(|()| laravel::str::uuid7());
    let own = HashMap::from([
        (storage, ServiceStatus::Down),
        (database, ServiceStatus::Up),
        (webshop, ServiceStatus::AtRisk),
        (blog, ServiceStatus::Up),
    ]);
    let links = [
        link(database, storage, Impact::Critical),
        link(webshop, database, Impact::Critical),
    ];

    let readings = services::readings(&own, &links);

    assert_eq!(
        readings[&webshop],
        Reading {
            own: ServiceStatus::AtRisk,
            status: ServiceStatus::Down,
            cause: Some(storage)
        }
    );
    assert_eq!(readings[&database].cause, Some(storage));
    assert_eq!(readings[&storage].cause, None);
    assert_eq!(readings[&blog].status, ServiceStatus::Up);
}

#[test]
fn the_lightest_link_in_a_chain_decides() {
    let [storage, database, webshop] = [(); 3].map(|()| laravel::str::uuid7());
    let own = HashMap::from([
        (storage, ServiceStatus::Down),
        (database, ServiceStatus::Up),
        (webshop, ServiceStatus::Up),
    ]);
    let links = [
        link(database, storage, Impact::Supporting),
        link(webshop, database, Impact::Critical),
    ];

    let readings = services::readings(&own, &links);

    assert_eq!(readings[&database].status, ServiceStatus::Degraded);
    assert_eq!(readings[&webshop].status, ServiceStatus::Degraded);
    assert_eq!(readings[&webshop].cause, Some(storage));
}

#[test]
fn only_trouble_visitors_notice_travels() {
    let [database, webshop] = [(); 2].map(|()| laravel::str::uuid7());
    let links = [link(webshop, database, Impact::Critical)];

    for quiet in [
        ServiceStatus::AtRisk,
        ServiceStatus::Maintenance,
        ServiceStatus::Paused,
        ServiceStatus::Pending,
    ] {
        let own = HashMap::from([(database, quiet), (webshop, ServiceStatus::Up)]);
        let reading = services::readings(&own, &links)[&webshop];

        assert_eq!((reading.status, reading.cause), (ServiceStatus::Up, None), "{quiet:?}");
    }

    let own = HashMap::from([(database, ServiceStatus::Degraded), (webshop, ServiceStatus::Up)]);
    assert_eq!(
        services::readings(&own, &links)[&webshop].status,
        ServiceStatus::Degraded
    );
}

#[test]
fn a_service_with_trouble_of_its_own_is_its_own_cause() {
    let [database, webshop] = [(); 2].map(|()| laravel::str::uuid7());
    let own = HashMap::from([(database, ServiceStatus::Down), (webshop, ServiceStatus::Down)]);
    let links = [link(webshop, database, Impact::Critical)];

    let reading = services::readings(&own, &links)[&webshop];

    assert_eq!((reading.status, reading.cause), (ServiceStatus::Down, None));
}

#[test]
fn a_circle_silences_nobody() {
    let [a, b] = [(); 2].map(|()| laravel::str::uuid7());
    let own = HashMap::from([(a, ServiceStatus::Down), (b, ServiceStatus::Down)]);
    let links = [link(a, b, Impact::Critical), link(b, a, Impact::Critical)];

    let readings = services::readings(&own, &links);

    assert_eq!(readings[&a].cause, None);
    assert_eq!(readings[&b].cause, None);
    assert!(services::needs(&links, a, a));
}

#[laravel::test]
async fn a_service_reads_down_because_of_the_service_it_depends_on(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let storage = service("Storage", MonitorStatus::Down).await?;
    let database = service("Database", MonitorStatus::Up).await?;
    let web = create!(Monitor::factory() { name: "web", status: MonitorStatus::Up }).await?;

    app.put(format!("/services/{}", database.id))
        .acting_as(&admin)
        .json(json!({
            "name": "Database",
            "roles": [{ "kind": "database", "monitors": [{ "id": monitor_of(&database).await? }] }],
            "depends_on": [{ "id": storage.id }],
        }))
        .await
        .assert_redirect();
    app.post("/services")
        .acting_as(&admin)
        .json(json!({
            "name": "Webshop",
            "roles": [{ "kind": "frontend", "monitors": [{ "id": web.id }] }],
            "depends_on": [{ "id": database.id, "impact": "supporting" }],
        }))
        .await
        .assert_redirect();

    app.get("/services")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("services.0.name", "Storage")
        .equals("services.0.cause", json!(null))
        .equals("services.1.name", "Database")
        .equals("services.1.status", "down")
        .equals("services.1.own_status", "up")
        .equals("services.1.cause.name", "Storage")
        .equals("services.1.depends_on.0.name", "Storage")
        .equals("services.1.depends_on.0.impact", "critical")
        .equals("services.1.depends_on.0.status", "down")
        .equals("services.1.used_by.0.name", "Webshop")
        .equals("services.2.name", "Webshop")
        .equals("services.2.status", "degraded")
        .equals("services.2.cause.name", "Storage");

    let webshop = services::named("Webshop").await?.unwrap();
    app.get(format!("/services/{}", webshop.id))
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("service.status", "degraded")
        .equals("service.cause.id", storage.id.to_string())
        .equals("service.depends_on.0.name", "Database")
        .equals("service.depends_on.0.status", "down");

    app.get("/")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .has_count("services", 3)
        .equals("services.2.name", "Webshop")
        .equals("services.2.cause.name", "Storage");

    app.get(format!("/services/{}/edit", webshop.id))
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals(
            "service.depends_on",
            json!([{ "id": database.id, "impact": "supporting" }]),
        )
        .has_count("services", 2);

    Ok(())
}

#[laravel::test]
async fn a_service_refuses_to_depend_on_itself_or_in_a_circle(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let storage = service("Storage", MonitorStatus::Up).await?;
    let database = service("Database", MonitorStatus::Up).await?;
    let webshop = service("Webshop", MonitorStatus::Up).await?;
    services::set_dependencies(&database, vec![depends_on(&storage)]).await?;
    services::set_dependencies(&webshop, vec![depends_on(&database)]).await?;

    let storage_monitor = monitor_of(&storage).await?;
    let save = async |others: serde_json::Value| {
        app.put(format!("/services/{}", storage.id))
            .acting_as(&admin)
            .json(json!({
                "name": "Storage",
                "roles": [{ "kind": "storage", "monitors": [{ "id": storage_monitor }] }],
                "depends_on": others,
            }))
            .await
    };

    save(json!([{ "id": storage.id }]))
        .await
        .assert_invalid(&["depends_on.0"]);
    save(json!([{ "id": laravel::str::uuid7() }]))
        .await
        .assert_invalid(&["depends_on.0"]);
    // Webshop needs Storage through Database, so Storage cannot need Webshop.
    save(json!([{ "id": webshop.id }]))
        .await
        .assert_invalid(&["depends_on.0"]);

    let other = service("Mail", MonitorStatus::Up).await?;
    save(json!([{ "id": other.id }, { "id": other.id }]))
        .await
        .assert_invalid(&["depends_on.1"]);

    app.assert_database_count("service_dependencies", 2).await;

    app.get(format!("/services/{}/edit", storage.id))
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("services.0.name", "Database")
        .equals("services.0.needs_this", true)
        .equals("services.1.name", "Mail")
        .equals("services.1.needs_this", false);

    Ok(())
}

#[laravel::test]
async fn saving_a_service_replaces_what_it_depends_on_and_deleting_one_unties_it(
    app: Application,
) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let storage = service("Storage", MonitorStatus::Up).await?;
    let database = service("Database", MonitorStatus::Up).await?;
    let webshop = service("Webshop", MonitorStatus::Up).await?;
    services::set_dependencies(&webshop, vec![depends_on(&storage), depends_on(&database)]).await?;

    app.put(format!("/services/{}", webshop.id))
        .acting_as(&admin)
        .json(json!({
            "name": "Webshop",
            "roles": [{ "kind": "frontend", "monitors": [{ "id": monitor_of(&webshop).await? }] }],
            "depends_on": [{ "id": database.id }],
        }))
        .await
        .assert_redirect();

    app.assert_database_count("service_dependencies", 1).await;
    app.assert_database_has(
        "service_dependencies",
        json!({ "depends_on_service_id": database.id, "impact": "critical" }),
    )
    .await;

    app.delete(format!("/services/{}", database.id))
        .acting_as(&admin)
        .await
        .assert_redirect();

    app.assert_database_count("service_dependencies", 0).await;
    app.assert_database_count("services", 2).await;

    Ok(())
}

fn depends_on(service: &Service) -> services::DependencySettings {
    services::DependencySettings {
        service_id: service.id,
        impact: None,
    }
}
