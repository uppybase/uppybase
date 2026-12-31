use app::actions::services::{self, Member};
use app::jobs::CheckMonitor;
use app::models::{
    DisplayStatus, Impact, Incident, MaintenanceWindow, Monitor, MonitorEnvironment, MonitorStatus, Requirement,
    Service, ServiceRole, ServiceRoleMember, ServiceStatus, User,
};
use laravel::model::create;
use laravel::queue;
use laravel::str::Uuid;
use laravel::testing::prelude::*;

fn members(statuses: &[DisplayStatus]) -> Vec<Member> {
    statuses
        .iter()
        .map(|status| Member {
            status: *status,
            is_primary: false,
        })
        .collect()
}

fn role(kind: &str, monitors: &[&Monitor]) -> serde_json::Value {
    json!({
        "kind": kind,
        "monitors": monitors.iter().map(|monitor| json!({ "id": monitor.id })).collect::<Vec<_>>(),
    })
}

async fn role_of(service: &Service, name: &str) -> laravel::Result<ServiceRole> {
    service.roles().filter(ServiceRole::name.eq(name)).first_or_fail().await
}

async fn member_ids(role: &ServiceRole) -> laravel::Result<Vec<Uuid>> {
    let mut ids: Vec<Uuid> = role
        .members()
        .get()
        .await?
        .iter()
        .map(|member| member.monitor_id)
        .collect();
    ids.sort();

    Ok(ids)
}

#[test]
fn a_role_reads_from_how_many_of_its_monitors_work() {
    use DisplayStatus::{Degraded, Down, Maintenance, Paused, Pending, Up};

    type Case = (Requirement, Option<i32>, &'static [DisplayStatus], ServiceStatus, usize);
    let cases: [Case; 14] = [
        (Requirement::Redundant, None, &[Up, Up], ServiceStatus::Up, 1),
        (Requirement::Redundant, None, &[Up, Down], ServiceStatus::AtRisk, 1),
        (Requirement::Redundant, None, &[Down, Down], ServiceStatus::Down, 1),
        (Requirement::Quorum, None, &[Up, Up, Down], ServiceStatus::AtRisk, 2),
        (Requirement::Quorum, None, &[Up, Down, Down], ServiceStatus::Down, 2),
        (Requirement::Quorum, None, &[Up, Up, Down, Down], ServiceStatus::Down, 3),
        (Requirement::Custom, Some(2), &[Up, Up, Down], ServiceStatus::AtRisk, 2),
        (Requirement::Custom, Some(5), &[Up, Up], ServiceStatus::Up, 2),
        (Requirement::All, None, &[Up, Down], ServiceStatus::Down, 2),
        (Requirement::All, None, &[Up, Degraded], ServiceStatus::Degraded, 2),
        (
            Requirement::Redundant,
            None,
            &[Up, Maintenance],
            ServiceStatus::AtRisk,
            1,
        ),
        (
            Requirement::Redundant,
            None,
            &[Down, Maintenance],
            ServiceStatus::Down,
            1,
        ),
        (
            Requirement::All,
            None,
            &[Up, Maintenance],
            ServiceStatus::Maintenance,
            2,
        ),
        (Requirement::All, None, &[Paused, Pending], ServiceStatus::Paused, 2),
    ];

    for (requirement, min_up, statuses, expected, minimum) in cases {
        let state = services::role_state(requirement, min_up, &members(statuses));

        assert_eq!(state.status, expected, "{requirement:?} over {statuses:?}");
        assert_eq!(state.minimum, minimum, "{requirement:?} over {statuses:?}");
    }

    assert_eq!(
        services::role_state(Requirement::All, None, &[]).status,
        ServiceStatus::Pending
    );
}

#[test]
fn a_role_is_down_without_its_primary_however_many_others_work() {
    let cluster = |primary: DisplayStatus| {
        [
            Member {
                status: primary,
                is_primary: true,
            },
            Member {
                status: DisplayStatus::Up,
                is_primary: false,
            },
            Member {
                status: DisplayStatus::Up,
                is_primary: false,
            },
        ]
    };

    let status = |primary| services::role_state(Requirement::Quorum, None, &cluster(primary)).status;

    assert_eq!(status(DisplayStatus::Down), ServiceStatus::Down);
    assert_eq!(status(DisplayStatus::Maintenance), ServiceStatus::Maintenance);
    assert_eq!(status(DisplayStatus::Up), ServiceStatus::Up);
}

#[test]
fn a_service_is_down_only_when_a_critical_role_is() {
    use Impact::{Critical, Supporting};

    assert_eq!(
        services::status([(Critical, ServiceStatus::Up), (Supporting, ServiceStatus::Down)]),
        ServiceStatus::Degraded
    );
    assert_eq!(
        services::status([(Critical, ServiceStatus::Down), (Supporting, ServiceStatus::Up)]),
        ServiceStatus::Down
    );
    assert_eq!(
        services::status([(Critical, ServiceStatus::AtRisk), (Supporting, ServiceStatus::Up)]),
        ServiceStatus::AtRisk
    );
    assert_eq!(
        services::status([(Critical, ServiceStatus::AtRisk), (Critical, ServiceStatus::Degraded)]),
        ServiceStatus::Degraded
    );
    assert_eq!(services::status([]), ServiceStatus::Pending);
}

#[laravel::test]
async fn an_admin_creates_a_service_and_each_role_gets_the_defaults_of_its_kind(
    app: Application,
) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let web_a = create!(Monitor::factory() { name: "web-a" }).await?;
    let web_b = create!(Monitor::factory() { name: "web-b" }).await?;
    let redis = create!(Monitor::factory() { name: "redis" }).await?;

    app.post("/services")
        .acting_as(&admin)
        .json(json!({
            "name": " Webshop ",
            "group": "Acme",
            "roles": [role("frontend", &[&web_a, &web_b]), role("cache", &[&redis])],
        }))
        .await
        .assert_redirect();

    let service = Service::query().with(Service::group).first_or_fail().await?;
    assert_eq!(service.name, "Webshop");
    assert_eq!(service.group.as_ref().map(|group| group.name.as_str()), Some("Acme"));

    let frontend = role_of(&service, "Front-end").await?;
    assert_eq!(frontend.impact, Impact::Critical);
    assert_eq!(frontend.requirement, Requirement::Redundant);
    assert_eq!(frontend.position, 0);
    assert_eq!(member_ids(&frontend).await?.len(), 2);

    let cache = role_of(&service, "Cache").await?;
    assert_eq!(cache.impact, Impact::Supporting);
    assert_eq!(cache.position, 1);

    app.assert_database_has(
        "log_entries",
        json!({ "event": "service.created", "subject_kind": "service", "subject_name": "Webshop" }),
    )
    .await;

    Ok(())
}

#[laravel::test]
async fn a_service_refuses_what_its_roles_cannot_mean(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let web = create!(Monitor::factory() { name: "web" }).await?;
    let db = create!(Monitor::factory() { name: "db" }).await?;
    let taken = create!(Monitor::factory() { name: "taken" }).await?;
    let other = create!(Service::factory() { name: "Billing" }).await?;
    let other_role = create!(ServiceRole::factory() { service_id: other.id }).await?;
    create!(ServiceRoleMember {
        service_role_id: other_role.id,
        monitor_id: taken.id
    })
    .await?;

    let post = async |body: serde_json::Value| app.post("/services").acting_as(&admin).json(body).await;

    post(json!({ "name": "billing", "roles": [role("api", &[&web])] }))
        .await
        .assert_invalid(&["name"]);
    post(json!({ "name": "Shop", "roles": [] }))
        .await
        .assert_invalid(&["roles"]);
    post(json!({ "name": "Shop", "roles": [role("api", &[])] }))
        .await
        .assert_invalid(&["roles.0.monitors"]);
    post(json!({ "name": "Shop", "roles": [role("api", &[&web, &web])] }))
        .await
        .assert_invalid(&["roles.0.monitors"]);
    post(json!({ "name": "Shop", "roles": [role("api", &[&web]), role("database", &[&taken])] }))
        .await
        .assert_invalid(&["roles.1.monitors"]);
    post(json!({
        "name": "Shop",
        "roles": [{ "kind": "database", "monitors": [{ "id": web.id, "primary": true }, { "id": db.id, "primary": true }] }],
    }))
    .await
    .assert_invalid(&["roles.0.monitors"]);
    post(json!({
        "name": "Shop",
        "roles": [{ "kind": "api", "requirement": "custom", "min_up": 3, "monitors": [{ "id": web.id }, { "id": db.id }] }],
    }))
    .await
    .assert_invalid(&["roles.0.min_up"]);

    app.assert_database_count("services", 1).await;

    Ok(())
}

#[laravel::test]
async fn a_monitor_may_play_two_roles_in_one_service(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let box_one = create!(Monitor::factory() { name: "box-1" }).await?;

    app.post("/services")
        .acting_as(&admin)
        .json(json!({ "name": "Shop", "roles": [role("app_server", &[&box_one]), role("workers", &[&box_one])] }))
        .await
        .assert_redirect();

    app.assert_database_count("service_role_members", 2).await;

    Ok(())
}

#[laravel::test]
async fn updating_a_service_keeps_the_roles_it_was_sent_and_drops_the_rest(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let web = create!(Monitor::factory() { name: "web" }).await?;
    let db_a = create!(Monitor::factory() { name: "db-a" }).await?;
    let db_b = create!(Monitor::factory() { name: "db-b" }).await?;
    let redis = create!(Monitor::factory() { name: "redis" }).await?;

    app.post("/services")
        .acting_as(&admin)
        .json(json!({
            "name": "Shop",
            "roles": [role("frontend", &[&web]), role("database", &[&db_a]), role("cache", &[&redis])],
        }))
        .await
        .assert_redirect();

    let service = Service::query().first_or_fail().await?;
    let database = role_of(&service, "Database").await?;

    app.put(format!("/services/{}", service.id))
        .acting_as(&admin)
        .json(json!({
            "name": "Shop",
            "roles": [
                {
                    "id": database.id,
                    "kind": "database",
                    "name": "Postgres",
                    "impact": "critical",
                    "requirement": "redundant",
                    "external": true,
                    "monitors": [{ "id": db_a.id, "primary": true }, { "id": db_b.id }],
                },
                role("frontend", &[&web]),
            ],
        }))
        .await
        .assert_redirect_to(format!("/services/{}", service.id));

    let postgres = role_of(&service, "Postgres").await?;
    assert_eq!(postgres.id, database.id);
    assert!(postgres.external);
    assert_eq!(postgres.position, 0);
    let mut expected = vec![db_a.id, db_b.id];
    expected.sort();
    assert_eq!(member_ids(&postgres).await?, expected);
    app.assert_database_has(
        "service_role_members",
        json!({ "monitor_id": db_a.id, "is_primary": true }),
    )
    .await;
    app.assert_database_count("service_roles", 2).await;
    app.assert_database_count("service_role_members", 3).await;
    app.assert_model_exists(&redis).await;

    Ok(())
}

#[laravel::test]
async fn deleting_a_service_keeps_its_monitors(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let web = create!(Monitor::factory() { name: "web" }).await?;
    let service = services::create(settings("Shop", &[("frontend", &[web.id])])).await?;

    app.delete(format!("/services/{}", service.id))
        .acting_as(&admin)
        .await
        .assert_redirect_to("/services");

    app.assert_model_missing(&service).await;
    app.assert_model_exists(&web).await;
    app.assert_database_count("service_roles", 0).await;
    app.assert_database_count("service_role_members", 0).await;

    Ok(())
}

#[laravel::test]
async fn the_overview_shows_each_service_with_its_roles_and_problems_first(app: Application) -> laravel::Result<()> {
    let viewer = User::factory().viewer().create().await?;
    let production = create!(MonitorEnvironment::factory() { name: "production" }).await?;
    let web_a = create!(Monitor::factory() {
        name: "web-a",
        status: MonitorStatus::Up,
        environment_id: Some(production.id),
    })
    .await?;
    let web_b = create!(Monitor::factory() { name: "web-b", status: MonitorStatus::Down }).await?;
    let redis = create!(Monitor::factory() { name: "redis", status: MonitorStatus::Down }).await?;
    let api = create!(Monitor::factory() { name: "api", status: MonitorStatus::Up }).await?;
    let db = create!(Monitor::factory() { name: "db", status: MonitorStatus::Up }).await?;
    let switch = create!(Monitor::factory() { name: "switch", status: MonitorStatus::Down }).await?;
    services::create(settings("Api", &[("api", &[api.id]), ("database", &[db.id])])).await?;
    services::create(settings("Shop", &[("frontend", &[web_a.id, web_b.id])])).await?;
    services::create(settings("Network", &[("other", &[switch.id])])).await?;
    services::create(settings("Search", &[("cache", &[redis.id])])).await?;

    app.get("/services")
        .acting_as(&viewer)
        .await
        .assert_inertia()
        .component("services/Index")
        .has_count("services", 4)
        .equals("services.0.name", "Network")
        .equals("services.0.status", "down")
        .equals("services.1.name", "Search")
        .equals("services.1.status", "degraded")
        .equals("services.2.name", "Shop")
        .equals("services.2.status", "at_risk")
        .equals("services.2.environments", json!(["production"]))
        .equals("services.2.roles.0.name", "Front-end")
        .equals("services.2.roles.0.working", 1)
        .equals("services.2.roles.0.total", 2)
        .equals("services.2.roles.0.minimum", 1)
        .equals("services.2.roles.0.monitors.0.name", "web-a")
        .equals("services.2.roles.0.monitors.1.status", "down")
        .equals("services.3.name", "Api")
        .equals("services.3.status", "up");

    Ok(())
}

#[laravel::test]
async fn a_monitor_under_maintenance_or_paused_leaves_its_role_without_margin(app: Application) -> laravel::Result<()> {
    let viewer = User::factory().viewer().create().await?;
    let web_a = create!(Monitor::factory() { name: "web-a", status: MonitorStatus::Up }).await?;
    let web_b = create!(Monitor::factory() { name: "web-b", status: MonitorStatus::Up }).await?;
    let db_a = create!(Monitor::factory() { name: "db-a", status: MonitorStatus::Up }).await?;
    let db_b = create!(Monitor::factory().paused() { name: "db-b", status: MonitorStatus::Up }).await?;
    let window = MaintenanceWindow::factory().create().await?;
    window.monitors().attach(&web_b).await?;
    let shop = services::create(settings("Shop", &[("frontend", &[web_a.id, web_b.id])])).await?;
    services::create(settings("Data", &[("cache", &[db_a.id, db_b.id])])).await?;

    app.get(format!("/services/{}", shop.id))
        .acting_as(&viewer)
        .await
        .assert_inertia()
        .component("services/Show")
        .equals("service.status", "at_risk")
        .equals("service.roles.0.monitors.1.status", "maintenance")
        .equals("activity", json!(null));

    app.get("/services")
        .acting_as(&viewer)
        .await
        .assert_inertia()
        .equals("services.0.status", "at_risk")
        .equals("services.1.status", "at_risk");

    Ok(())
}

#[laravel::test]
async fn an_admin_can_mute_and_unmute_a_service(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let web = Monitor::factory().create().await?;
    let service = services::create(settings("Shop", &[("frontend", &[web.id])])).await?;
    let url = format!("/services/{}/mute", service.id);

    app.post(&url)
        .acting_as(&admin)
        .from("/services")
        .await
        .assert_redirect_to("/services");
    let since = Service::find_or_fail(service.id).await?.muted_at;
    assert!(since.is_some());
    assert!(!Monitor::find_or_fail(web.id).await?.paused, "its checks go on");

    // Muting it again keeps since when.
    app.travel(1.hour());
    app.post(&url).acting_as(&admin).await.assert_redirect();
    assert_eq!(Service::find_or_fail(service.id).await?.muted_at, since);

    app.delete(&url)
        .acting_as(&admin)
        .from("/services")
        .await
        .assert_redirect_to("/services");
    assert!(Service::find_or_fail(service.id).await?.muted_at.is_none());
    app.assert_database_has("log_entries", json!({ "event": "service.muted" }))
        .await;
    app.assert_database_has("log_entries", json!({ "event": "service.unmuted" }))
        .await;

    Ok(())
}

#[laravel::test]
async fn an_admin_can_pause_and_resume_every_monitor_in_a_service(app: Application) -> laravel::Result<()> {
    app.freeze_second();
    let admin = User::factory().create().await?;
    let later = laravel::now().plus(1.hour());
    let web = create!(Monitor::factory() { next_check_at: later.clone() }).await?;
    let outsider = Monitor::factory().create().await?;
    let service = services::create(settings("Shop", &[("frontend", &[web.id])])).await?;
    let url = format!("/services/{}/pause", service.id);

    app.post(&url)
        .acting_as(&admin)
        .from("/services")
        .await
        .assert_redirect_to("/services");

    assert!(Monitor::find_or_fail(web.id).await?.paused);
    assert!(!Monitor::find_or_fail(outsider.id).await?.paused);
    app.get("/services")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("services.0.paused", true)
        .equals("services.0.status", "paused");

    app.delete(&url)
        .acting_as(&admin)
        .from("/services")
        .await
        .assert_redirect_to("/services");

    let web = Monitor::find_or_fail(web.id).await?;
    assert!(!web.paused);
    assert!(web.next_check_at <= laravel::now().timestamp());
    app.assert_database_has("log_entries", json!({ "event": "service.paused" }))
        .await;
    app.assert_database_has("log_entries", json!({ "event": "service.resumed" }))
        .await;

    Ok(())
}

#[laravel::test]
async fn a_service_made_from_a_selection_starts_with_a_role_per_kind_of_check(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let web = create!(Monitor::factory() { name: "web" }).await?;
    let cron = create!(Monitor::factory().push() { name: "cron" }).await?;
    let taken = create!(Monitor::factory() { name: "taken" }).await?;
    services::create(settings("Billing", &[("api", &[taken.id])])).await?;

    app.get(format!("/services/create?monitors={},{},{}", web.id, cron.id, taken.id))
        .acting_as(&admin)
        .await
        .assert_inertia()
        .component("services/Create")
        .has_count("service.roles", 2)
        .equals("service.roles.0.kind", "workers")
        .equals("service.roles.0.impact", "supporting")
        .equals("service.roles.1.kind", "frontend")
        .equals("service.roles.1.monitors.0.id", web.id)
        .has_count("monitors", 3)
        .equals("monitors.1.service", "Billing")
        .equals("monitors.2.service", json!(null))
        .equals("picked", json!({ "count": 3, "taken": 1 }))
        .has_count("kinds", 11);

    Ok(())
}

#[laravel::test]
async fn the_edit_form_opens_with_the_roles_as_saved(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let web = create!(Monitor::factory() { name: "web" }).await?;
    let service = services::create(settings("Shop", &[("frontend", &[web.id])])).await?;
    let frontend = role_of(&service, "Front-end").await?;

    app.get(format!("/services/{}/edit", service.id))
        .acting_as(&admin)
        .await
        .assert_inertia()
        .component("services/Edit")
        .equals("service.name", "Shop")
        .equals("service.roles.0.id", frontend.id)
        .equals("service.roles.0.requirement", "redundant")
        .equals("service.roles.0.monitors.0.id", web.id)
        .equals("monitors.0.service", json!(null));

    Ok(())
}

#[laravel::test]
async fn viewers_can_look_at_services_but_not_manage_them(app: Application) -> laravel::Result<()> {
    let viewer = User::factory().viewer().create().await?;
    let web = create!(Monitor::factory() { name: "web" }).await?;
    let service = services::create(settings("Shop", &[("frontend", &[web.id])])).await?;
    let url = format!("/services/{}", service.id);

    app.get("/services").await.assert_redirect_to("/login");
    app.get(&url).acting_as(&viewer).await.assert_ok();
    app.get("/services/create").acting_as(&viewer).await.assert_forbidden();
    app.get(format!("{url}/edit"))
        .acting_as(&viewer)
        .await
        .assert_forbidden();
    app.post("/services")
        .acting_as(&viewer)
        .json(json!({ "name": "New", "roles": [role("api", &[&web])] }))
        .await
        .assert_forbidden();
    app.put(&url)
        .acting_as(&viewer)
        .json(json!({ "name": "Renamed", "roles": [role("api", &[&web])] }))
        .await
        .assert_forbidden();
    app.delete(&url).acting_as(&viewer).await.assert_forbidden();
    app.post(format!("{url}/pause"))
        .acting_as(&viewer)
        .await
        .assert_forbidden();
    app.post(format!("{url}/mute"))
        .acting_as(&viewer)
        .await
        .assert_forbidden();

    assert_eq!(Service::find_or_fail(service.id).await?.name, "Shop");
    assert!(!Monitor::find_or_fail(web.id).await?.paused);

    Ok(())
}

fn settings(name: &str, roles: &[(&str, &[Uuid])]) -> services::ServiceSettings {
    services::ServiceSettings {
        name: name.into(),
        group: None,
        roles: roles
            .iter()
            .map(|(kind, monitor_ids)| services::RoleSettings {
                id: None,
                kind: serde_json::from_value(json!(kind)).unwrap(),
                name: None,
                impact: None,
                requirement: None,
                min_up: None,
                external: false,
                members: monitor_ids
                    .iter()
                    .map(|monitor_id| services::MemberSettings {
                        monitor_id: *monitor_id,
                        is_primary: false,
                    })
                    .collect(),
            })
            .collect(),
        dependencies: Vec::new(),
        muted: None,
        identity: Default::default(),
    }
}

#[laravel::test]
async fn the_dashboard_and_the_command_palette_know_the_services(app: Application) -> laravel::Result<()> {
    let viewer = User::factory().viewer().create().await?;
    let web = create!(Monitor::factory() { name: "web", status: MonitorStatus::Up }).await?;
    let db = create!(Monitor::factory() { name: "db", status: MonitorStatus::Down }).await?;
    let redis = create!(Monitor::factory() { name: "redis", status: MonitorStatus::Down }).await?;
    services::create(settings("Blog", &[("frontend", &[web.id])])).await?;
    services::create(settings("Search", &[("cache", &[redis.id])])).await?;
    services::create(settings("Shop", &[("database", &[db.id])])).await?;

    app.get("/")
        .acting_as(&viewer)
        .await
        .assert_inertia()
        .has_count("services", 2)
        .equals("services.0.name", "Shop")
        .equals("services.0.status", "down")
        .equals("services.1.name", "Search")
        .equals("services.1.status", "degraded");

    app.get("/command-palette/results?search=s")
        .acting_as(&viewer)
        .await
        .assert_ok()
        .assert_json_missing_path("services.2")
        .assert_json_path("services.0.name", "Search")
        .assert_json_path("services.0.status", "degraded")
        .assert_json_path("services.1.name", "Shop")
        .assert_json_path("services.1.status", "down");

    app.get("/monitors")
        .acting_as(&viewer)
        .await
        .assert_inertia()
        .equals("hasServices", true);

    Ok(())
}

#[laravel::test]
async fn a_monitor_names_the_service_it_sits_in(app: Application) -> laravel::Result<()> {
    let viewer = User::factory().viewer().create().await?;
    let web = create!(Monitor::factory() { name: "web" }).await?;
    let loose = create!(Monitor::factory() { name: "loose" }).await?;
    let service = services::create(settings("Shop", &[("frontend", &[web.id])])).await?;

    app.get(format!("/monitors/{}", web.id))
        .acting_as(&viewer)
        .await
        .assert_inertia()
        .equals("monitor.service.id", service.id.to_string())
        .equals("monitor.service.name", "Shop");

    app.get("/monitors")
        .acting_as(&viewer)
        .await
        .assert_inertia()
        .equals("monitors.0.name", "loose")
        .equals("monitors.0.service", json!(null))
        .equals("monitors.1.service.name", "Shop");

    let incident = create!(Incident {
        monitor: &web,
        cause: "Timeout",
        started_at: laravel::now()
    })
    .await?;
    app.get(format!("/incidents/{}", incident.id))
        .acting_as(&viewer)
        .await
        .assert_inertia()
        .equals("service.name", "Shop")
        .equals("incident.monitor.paused", false);

    app.assert_model_exists(&loose).await;

    Ok(())
}

#[laravel::test]
async fn checking_a_service_checks_each_of_its_running_monitors(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let viewer = User::factory().viewer().create().await?;
    let web = Monitor::factory().create().await?;
    let paused = create!(Monitor::factory() { paused: true }).await?;
    let outsider = Monitor::factory().create().await?;
    let service = services::create(settings("Shop", &[("frontend", &[web.id, paused.id])])).await?;
    let url = format!("/services/{}/checks", service.id);
    let queue = queue::fake().only::<CheckMonitor>();

    app.post(&url).acting_as(&viewer).await.assert_forbidden();
    queue.assert_pushed_times::<CheckMonitor>(0);

    app.post(&url)
        .acting_as(&admin)
        .from("/services")
        .await
        .assert_redirect_to("/services");

    queue.assert_pushed_times::<CheckMonitor>(1);
    queue.assert_pushed_where::<CheckMonitor>(|job| job.monitor_id == web.id);
    app.assert_database_has("log_entries", json!({ "event": "service.checked" }))
        .await;
    app.assert_model_exists(&outsider).await;

    Ok(())
}

#[laravel::test]
async fn a_service_page_says_which_incidents_are_open_and_since_when_a_monitor_is_down(
    app: Application,
) -> laravel::Result<()> {
    app.freeze_second();
    let viewer = User::factory().viewer().create().await?;
    let since = laravel::now().minus(2.hours());
    let web = create!(Monitor::factory() {
        name: "web",
        status: MonitorStatus::Down,
        status_changed_at: since.clone(),
    })
    .await?;
    let other = Monitor::factory().create().await?;
    let service = services::create(settings("Shop", &[("frontend", &[web.id])])).await?;
    let open = create!(Incident {
        monitor: &web,
        cause: "Timeout",
        started_at: since.clone()
    })
    .await?;
    create!(Incident {
        monitor: &web,
        cause: "Timeout",
        started_at: laravel::now().minus(2.days()),
        resolved_at: laravel::now().minus(1.day()),
    })
    .await?;
    create!(Incident {
        monitor: &other,
        cause: "Timeout",
        started_at: laravel::now()
    })
    .await?;

    app.get(format!("/services/{}", service.id))
        .acting_as(&viewer)
        .await
        .assert_inertia()
        .has_count("incidents", 1)
        .equals("incidents.0.id", open.id.to_string())
        .equals("incidents.0.monitor", "web")
        .equals("service.roles.0.monitors.0.status_changed_at", json!(since.timestamp()));

    Ok(())
}

#[laravel::test]
async fn maintenance_planned_from_a_service_starts_with_its_monitors(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let web = Monitor::factory().create().await?;

    app.get(format!("/maintenance/create?monitors={},nonsense", web.id))
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("window.monitor_ids", json!([web.id]));

    Ok(())
}
