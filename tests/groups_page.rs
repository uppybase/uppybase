use app::models::{
    Incident, LogEntry, MaintenanceWindow, Monitor, MonitorGroup, MonitorStatus, NotificationChannel, Service,
    ServiceRole, ServiceRoleMember, StatusPage, User,
};
use laravel::model::create;
use laravel::testing::prelude::*;

#[laravel::test]
async fn a_group_has_all_that_is_about_it_on_one_page(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let admin = User::factory().create().await?;
    let acme = create!(MonitorGroup::factory() { name: "Acme" }).await?;
    let since = laravel::now().minus(20.minutes());
    let shop = create!(Monitor::factory() {
        name: "Shop",
        group_id: acme.id,
        status: MonitorStatus::Down,
        status_changed_at: since.clone(),
    })
    .await?;
    let blog = create!(Monitor::factory() { name: "Blog", group_id: acme.id, status: MonitorStatus::Up }).await?;
    let other = create!(Monitor::factory() { name: "Other", status: MonitorStatus::Down }).await?;

    let service = create!(Service::factory() { name: "Checkout" }).await?;
    create!(Service::factory() { name: "Elsewhere" }).await?;
    let role = create!(ServiceRole::factory() { service_id: service.id }).await?;
    create!(ServiceRoleMember {
        service_role_id: role.id,
        monitor_id: blog.id
    })
    .await?;

    let old = laravel::now().minus(3.days());
    create!(Incident {
        monitor_id: shop.id,
        cause: "Timed out",
        started_at: old.clone(),
        resolved_at: old,
    })
    .await?;
    let open = create!(Incident {
        monitor_id: shop.id,
        cause: "HTTP 502",
        started_at: since
    })
    .await?;
    create!(Incident {
        monitor_id: other.id,
        started_at: laravel::now()
    })
    .await?;

    let page = create!(StatusPage::factory() { name: "Acme status" }).await?;
    page.monitors().attach(&shop).await?;
    page.monitors().attach(&other).await?;
    StatusPage::factory().create().await?;
    let window = create!(MaintenanceWindow::factory() {
        title: "Move",
        starts_at: laravel::now().plus(1.days()),
        ends_at: laravel::now().plus(2.days()),
    })
    .await?;
    window.monitors().attach(&blog).await?;
    let ops = create!(NotificationChannel::factory() { name: "Ops" }).await?;
    shop.notification_channels().attach(&ops).await?;
    NotificationChannel::factory().create().await?;

    app.get(format!("/groups/{}", acme.id))
        .acting_as(&admin)
        .await
        .assert_ok()
        .assert_inertia()
        .component("groups/Show")
        .equals("group.name", "Acme")
        .equals("status", "down")
        .has_count("monitors", 2)
        .equals("down.total", 1)
        .equals("down.monitors.0.name", "Shop")
        .equals("down.monitors.0.cause", "HTTP 502")
        .equals("down.monitors.0.incident_id", open.id)
        .has_count("services", 1)
        .equals("services.0.name", "Checkout")
        .equals("incidents.open", 1)
        .has_count("incidents.latest", 2)
        .equals("incidents.latest.0.cause", "HTTP 502")
        .equals("incidents.latest.1.cause", "Timed out")
        .has_count("maintenance", 1)
        .equals("maintenance.0.covered", 1)
        .has_count("statusPages", 1)
        .equals("statusPages.0.shared", true)
        .has_count("channels.chosen", 1)
        .equals("channels.chosen.0.name", "Ops");

    Ok(())
}

#[laravel::test]
async fn a_viewer_sees_of_a_group_only_what_they_see_elsewhere(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let viewer = User::factory().viewer().create().await?;
    let acme = MonitorGroup::factory().create().await?;
    let shop = create!(Monitor::factory() { group_id: acme.id }).await?;
    let page = StatusPage::factory().create().await?;
    page.monitors().attach(&shop).await?;
    app.post(format!("/groups/{}/pause", acme.id)).acting_as(&admin).await;
    let url = format!("/groups/{}", acme.id);

    app.get(&url)
        .acting_as(&admin)
        .await
        .assert_inertia()
        .has_count("statusPages", 1)
        .has_count("activity", 1);
    app.get(&url)
        .acting_as(&viewer)
        .await
        .assert_ok()
        .assert_inertia()
        .has_count("monitors", 1)
        .equals("statusPages", json!(null))
        .equals("activity", json!(null))
        .equals("offboarding", json!(null));

    Ok(())
}

#[laravel::test]
async fn the_log_can_be_narrowed_to_everything_of_a_group(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let acme = create!(MonitorGroup::factory() { name: "Acme" }).await?;
    let shop = create!(Monitor::factory() { name: "Shop", group_id: acme.id }).await?;
    let other = create!(Monitor::factory() { name: "Other" }).await?;

    for url in [
        format!("/monitors/{}/pause", shop.id),
        format!("/monitors/{}/pause", other.id),
        format!("/groups/{}/pause", acme.id),
    ] {
        app.post(url).acting_as(&admin).await;
    }
    assert_eq!(LogEntry::query().count().await?, 3);

    app.get(format!("/logs?group={}", acme.id))
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("group.name", "Acme")
        .has_count("entries.data", 2)
        .equals("entries.data.0.subject_name", "Acme")
        .equals("entries.data.1.subject_name", "Shop");

    Ok(())
}
