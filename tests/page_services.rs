use app::actions::service_incidents;
use app::models::{
    ApiKey, Impact, Incident, MaintenanceWindow, Monitor, MonitorStatus, PageService, PageServiceRole, Requirement,
    Service, ServiceDependency, ServiceRole, ServiceRoleMember, StatusPage, User,
};
use laravel::model::{create, update};
use laravel::testing::prelude::*;

async fn monitor(name: &str, status: MonitorStatus) -> laravel::Result<Monitor> {
    create!(Monitor::factory() { name, status }).await
}

async fn role(service: &Service, name: &str, impact: Impact, monitors: &[&Monitor]) -> laravel::Result<ServiceRole> {
    let role = create!(ServiceRole::factory() {
        service_id: service.id,
        name,
        impact,
        requirement: Requirement::Redundant,
    })
    .await?;

    for monitor in monitors {
        create!(ServiceRoleMember {
            service_role_id: role.id,
            monitor_id: monitor.id
        })
        .await?;
    }

    Ok(role)
}

async fn show(page: &StatusPage, service: &Service, public_name: Option<&str>) -> laravel::Result<PageService> {
    create!(PageService {
        status_page_id: page.id,
        service_id: service.id,
        public_name: public_name.map(str::to_owned),
        position: 0,
    })
    .await
}

/// A webshop with a front and a cache, that needs a database nobody outside should hear of.
struct Shop {
    page: StatusPage,
    webshop: Service,
    front: ServiceRole,
    web: Monitor,
    spare: Monitor,
    cache: Monitor,
    node: Monitor,
}

async fn shop() -> laravel::Result<Shop> {
    let page = create!(StatusPage::factory() { slug: "acme" }).await?;
    let web = monitor("secret-web-1", MonitorStatus::Up).await?;
    let spare = monitor("secret-web-2", MonitorStatus::Up).await?;
    let cache = monitor("secret-redis", MonitorStatus::Up).await?;
    let node = monitor("secret-pg", MonitorStatus::Up).await?;
    let webshop = create!(Service::factory() { name: "secret-shop-eu" }).await?;
    let database = create!(Service::factory() { name: "secret-database" }).await?;
    let front = role(&webshop, "secret-front", Impact::Critical, &[&web, &spare]).await?;
    role(&webshop, "secret-cache", Impact::Supporting, &[&cache]).await?;
    role(&database, "secret-cluster", Impact::Critical, &[&node]).await?;
    create!(ServiceDependency {
        service_id: webshop.id,
        depends_on_service_id: database.id,
        impact: Impact::Critical,
    })
    .await?;
    show(&page, &webshop, Some("Webshop")).await?;
    service_incidents::sync().await?;

    Ok(Shop {
        page,
        webshop,
        front,
        web,
        spare,
        cache,
        node,
    })
}

async fn turn(monitor: &Monitor, status: MonitorStatus) -> laravel::Result<()> {
    let mut monitor = Monitor::find_or_fail(monitor.id).await?;
    update!(monitor { status }).await?;

    service_incidents::sync().await
}

#[laravel::test]
async fn an_outage_deep_inside_reads_as_an_outage_without_saying_where(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let shop = shop().await?;
    app.travel(1.day());
    turn(&shop.node, MonitorStatus::Down).await?;
    app.travel(6.hours());

    let response = app.get("/status/acme").await;

    response
        .assert_inertia()
        .equals("status.overall", "major_outage")
        .has_count("status.services", 1)
        .equals("status.services.0.name", "Webshop")
        .equals("status.services.0.status", "down")
        .equals("status.services.0.uptime", 0.8)
        .has_count("status.services.0.days", 90)
        .has_count("status.services.0.parts", 0)
        .missing("status.services.0.id")
        .missing("status.services.0.cause")
        .has_count("status.monitors", 0)
        .has_count("status.incidents", 1)
        .equals("status.incidents.0.name", "Webshop")
        .equals("status.incidents.0.resolved_at", json!(null));
    response.assert_dont_see("secret");

    app.get("/status/acme/badge.svg")
        .await
        .assert_see("major outage")
        .assert_dont_see("secret");

    Ok(())
}

#[laravel::test]
async fn only_the_roles_someone_chose_are_shown_by_their_public_name(app: Application) -> laravel::Result<()> {
    let shop = shop().await?;
    let shown = PageService::query().first_or_fail().await?;
    create!(PageServiceRole {
        page_service_id: shown.id,
        service_role_id: shop.front.id,
        public_name: Some("Checkout".to_owned()),
    })
    .await?;
    turn(&shop.cache, MonitorStatus::Down).await?;

    let response = app.get("/status/acme").await;

    response
        .assert_inertia()
        .equals("status.overall", "partial_outage")
        .equals("status.services.0.status", "degraded")
        .equals(
            "status.services.0.parts",
            json!([{ "name": "Checkout", "status": "up" }]),
        )
        .has_count("status.incidents", 0);
    response.assert_dont_see("secret");

    Ok(())
}

#[laravel::test]
async fn visitors_do_not_hear_of_lost_margin_slowness_or_a_paused_part(app: Application) -> laravel::Result<()> {
    let mut shop = shop().await?;
    turn(&shop.spare, MonitorStatus::Down).await?;
    update!(shop.web { degraded: true }).await?;
    update!(shop.cache { paused: true }).await?;

    let response = app.get("/status/acme").await;

    response
        .assert_inertia()
        .equals("status.overall", "operational")
        .equals("status.services.0.status", "up");
    response.assert_dont_see("at_risk").assert_dont_see("secret");

    Ok(())
}

#[laravel::test]
async fn work_inside_a_service_is_announced_without_its_title_and_only_when_noticeable(
    app: Application,
) -> laravel::Result<()> {
    let shop = shop().await?;
    let window = create!(MaintenanceWindow::factory() {
        title: "secret-web rollout",
        description: "Moving secret-web to new hardware.",
    })
    .await?;
    window.monitors().attach(&shop.web).await?;

    app.get("/status/acme")
        .await
        .assert_inertia()
        .has_count("status.maintenance", 0)
        .equals("status.services.0.status", "up");

    window.monitors().attach(&shop.spare).await?;
    app.travel(31.seconds());
    let response = app.get("/status/acme").await;

    response
        .assert_inertia()
        .equals("status.overall", "maintenance")
        .equals("status.services.0.status", "maintenance")
        .has_count("status.maintenance", 1)
        .equals("status.maintenance.0.title", json!(null))
        .equals("status.maintenance.0.description", json!(null))
        .equals("status.maintenance.0.affects", json!(["Webshop"]));
    response.assert_dont_see("secret");

    Ok(())
}

#[laravel::test]
async fn a_monitor_on_the_page_itself_stays_next_to_its_service(app: Application) -> laravel::Result<()> {
    let shop = shop().await?;
    let loose = monitor("API", MonitorStatus::Up).await?;
    role(&shop.webshop, "secret-api", Impact::Supporting, &[&loose]).await?;
    shop.page.monitors().attach(&loose).await?;
    turn(&loose, MonitorStatus::Down).await?;
    create!(Incident {
        monitor: &loose,
        cause: "secret-cause",
        started_at: laravel::now()
    })
    .await?;

    let response = app.get("/status/acme").await;

    response
        .assert_inertia()
        .has_count("status.services", 1)
        .has_count("status.monitors", 1)
        .equals("status.monitors.0.name", "API")
        .has_count("status.incidents", 1)
        .equals("status.incidents.0.name", "API");
    response.assert_dont_see("secret");

    Ok(())
}

#[laravel::test]
async fn services_are_chosen_ordered_and_named_in_the_form(app: Application) -> laravel::Result<()> {
    let shop = shop().await?;
    let blog = create!(Service::factory() { name: "Blog" }).await?;
    let admin = User::factory().create().await?;
    let elsewhere = role(&blog, "Elsewhere", Impact::Critical, &[]).await?;
    let url = format!("/status-pages/{}", shop.page.id);
    let gone = laravel::str::uuid7();

    app.put(&url)
        .acting_as(&admin)
        .json(json!({
            "name": "Acme",
            "slug": "acme",
            "services": [
                { "id": blog.id, "public_name": "  " },
                { "id": gone },
                {
                    "id": shop.webshop.id,
                    "public_name": " Our shop ",
                    "roles": [{ "id": shop.front.id, "public_name": "Checkout" }, { "id": elsewhere.id }],
                },
                { "id": blog.id },
            ],
        }))
        .await
        .assert_redirect_to("/status-pages");

    let expected = json!([
        { "id": blog.id, "public_name": null, "roles": [] },
        {
            "id": shop.webshop.id,
            "public_name": "Our shop",
            "roles": [{ "id": shop.front.id, "public_name": "Checkout" }],
        },
    ]);
    app.get(format!("{url}/edit"))
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("page.services", expected.clone())
        .has_count("services", 3);
    app.get("/status-pages")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("pages.0.services_count", 2);
    app.get("/status/acme")
        .await
        .assert_inertia()
        .equals("status.services.0.name", "Blog")
        .equals("status.services.1.name", "Our shop");

    // Left out, the services stay as they are.
    app.put(&url)
        .acting_as(&admin)
        .json(json!({ "name": "Acme", "slug": "acme" }))
        .await
        .assert_redirect_to("/status-pages");
    assert_eq!(PageService::query().count().await?, 2);

    app.put(&url)
        .acting_as(&admin)
        .json(json!({ "name": "Acme", "slug": "acme", "services": [{ "id": blog.id, "public_name": "x".repeat(65) }] }))
        .await
        .assert_invalid(&["services.0.public_name"]);

    Ok(())
}

#[laravel::test]
async fn a_new_role_stays_hidden_and_a_deleted_service_leaves_the_page(app: Application) -> laravel::Result<()> {
    let shop = shop().await?;
    role(&shop.webshop, "secret-queue", Impact::Critical, &[&shop.web]).await?;

    let response = app.get("/status/acme").await;
    response.assert_inertia().has_count("status.services.0.parts", 0);
    response.assert_dont_see("secret");

    shop.webshop.delete().await?;
    app.travel(31.seconds());
    app.get("/status/acme")
        .await
        .assert_inertia()
        .has_count("status.services", 0)
        .equals("status.overall", "unknown");

    Ok(())
}

#[laravel::test]
async fn the_api_reads_and_writes_the_services_of_a_page(app: Application) -> laravel::Result<()> {
    let shop = shop().await?;
    let admin = User::factory().create().await?;
    let token = ApiKey::generate_token();
    create!(ApiKey {
        user: &admin,
        name: "CI",
        token_hash: ApiKey::hash(&token),
        token_prefix: ApiKey::prefix(&token),
    })
    .await?;

    app.post("/api/v1/status-pages")
        .token(&token)
        .json(json!({
            "name": "Shops",
            "slug": "shops",
            "services": [{ "id": shop.webshop.id, "roles": [{ "id": shop.front.id }] }],
        }))
        .await
        .assert_created()
        .assert_json_path(
            "services",
            json!([{
                "id": shop.webshop.id,
                "public_name": null,
                "roles": [{ "id": shop.front.id, "public_name": null }],
            }]),
        );

    Ok(())
}

#[laravel::test]
async fn the_list_of_pages_reads_each_as_its_visitors_do(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let shop = shop().await?;
    let calm = create!(StatusPage::factory() { name: "Calm", slug: "calm" }).await?;
    calm.monitors().attach(&shop.web).await?;
    let partial = create!(StatusPage::factory() { name: "Partial", slug: "partial" }).await?;
    partial.monitors().attach([&shop.web, &shop.node]).await?;
    let empty = create!(StatusPage::factory() { name: "Empty", slug: "empty" }).await?;
    // The page of the webshop does not show the database that takes it down.
    turn(&shop.node, MonitorStatus::Down).await?;

    let listed = app.get("/status-pages").acting_as(&admin).await.assert_inertia();
    let listed = serde_json::to_value(listed.page()).expect("an Inertia page serializes")["props"]["pages"].clone();

    for (page, overall) in [
        (&shop.page, "major_outage"),
        (&calm, "operational"),
        (&partial, "partial_outage"),
        (&empty, "unknown"),
    ] {
        let row = listed
            .as_array()
            .and_then(|pages| pages.iter().find(|row| row["slug"] == page.slug.as_str()));

        assert_eq!(row.map(|row| &row["overall"]), Some(&json!(overall)), "{}", page.slug);
        app.get(format!("/status/{}", page.slug))
            .await
            .assert_inertia()
            .equals("status.overall", overall);
    }

    Ok(())
}
