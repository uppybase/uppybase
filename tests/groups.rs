use app::models::{MaintenanceWindow, Monitor, MonitorGroup, MonitorStatus, User};
use laravel::model::create;
use laravel::str::Uuid;
use laravel::testing::prelude::*;

fn ping_form(name: &str, group: serde_json::Value) -> serde_json::Value {
    json!({
        "name": name,
        "kind": "ping",
        "host": "10.0.0.1",
        "interval_seconds": 60,
        "timeout_seconds": 10,
        "group": group,
    })
}

async fn group_name(monitor_id: Uuid) -> laravel::Result<Option<String>> {
    let monitor = Monitor::query().with(Monitor::group).find_or_fail(monitor_id).await?;

    Ok(monitor.group.as_ref().map(|group| group.name.clone()))
}

#[laravel::test]
async fn a_monitor_can_be_created_in_a_new_or_existing_group(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;

    app.post("/monitors")
        .acting_as(&admin)
        .json(ping_form("Router", json!(" Acme ")))
        .await
        .assert_redirect_to("/monitors");
    app.post("/monitors")
        .acting_as(&admin)
        .json(ping_form("Switch", json!("ACME")))
        .await
        .assert_redirect_to("/monitors");

    let group = MonitorGroup::query().first_or_fail().await?;
    assert_eq!(group.name, "Acme");
    app.assert_database_count("monitor_groups", 1).await;
    app.assert_database_count("monitors", 2).await;
    app.assert_database_has("monitors", json!({ "name": "Switch", "group_id": group.id }))
        .await;

    Ok(())
}

#[laravel::test]
async fn a_monitor_can_change_keep_and_leave_its_group(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let acme = create!(MonitorGroup::factory() { name: "Acme" }).await?;
    let globex = create!(MonitorGroup::factory() { name: "Globex" }).await?;
    let monitor = create!(Monitor::factory() { group_id: Some(acme.id) }).await?;
    let url = format!("/monitors/{}", monitor.id);

    app.put(&url)
        .acting_as(&admin)
        .json(ping_form("Router", json!("globex")))
        .await
        .assert_redirect_to("/monitors");
    assert_eq!(group_name(monitor.id).await?.as_deref(), Some("Globex"));

    app.put(&url)
        .acting_as(&admin)
        .json(json!({
            "name": "Router",
            "kind": "ping",
            "host": "10.0.0.1",
            "interval_seconds": 60,
            "timeout_seconds": 10,
        }))
        .await
        .assert_redirect_to("/monitors");
    assert_eq!(group_name(monitor.id).await?.as_deref(), Some("Globex"));

    app.put(&url)
        .acting_as(&admin)
        .json(ping_form("Router", json!("")))
        .await
        .assert_redirect_to("/monitors");
    assert_eq!(group_name(monitor.id).await?, None);

    app.put(&url)
        .acting_as(&admin)
        .json(ping_form("Router", json!("x".repeat(65))))
        .await
        .assert_invalid(&["group"]);

    app.assert_model_exists(&acme).await;
    app.assert_model_exists(&globex).await;
    app.assert_database_count("monitor_groups", 2).await;

    Ok(())
}

#[laravel::test]
async fn the_monitor_pages_show_the_group(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let acme = create!(MonitorGroup::factory() { name: "Acme" }).await?;
    create!(MonitorGroup::factory() { name: "Unused" }).await?;
    let monitor = create!(Monitor::factory() { group_id: Some(acme.id) }).await?;

    app.get(format!("/monitors/{}/edit", monitor.id))
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("monitor.group", "Acme")
        .has_count("groupOptions", 2)
        .equals("groupOptions.0.name", "Acme");

    app.get("/monitors/create")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("monitor.group", json!(null))
        .has_count("groupOptions", 2);

    app.get(format!("/monitors/{}", monitor.id))
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("monitor.group.name", "Acme");

    Ok(())
}

#[laravel::test]
async fn the_overview_shows_a_section_per_group_with_ungrouped_monitors_last(app: Application) -> laravel::Result<()> {
    let viewer = User::factory().viewer().create().await?;
    let billing = create!(MonitorGroup::factory() { name: "billing" }).await?;
    let acme = create!(MonitorGroup::factory() { name: "Acme" }).await?;
    create!(MonitorGroup::factory() { name: "Empty" }).await?;
    let invoices = create!(Monitor::factory() { name: "Invoices", group_id: Some(billing.id) }).await?;
    let website = create!(Monitor::factory() { name: "Website", group_id: Some(acme.id) }).await?;
    let api = create!(Monitor::factory() { name: "API", group_id: Some(acme.id) }).await?;
    let backup = create!(Monitor::factory() { name: "Backup" }).await?;

    app.get("/monitors")
        .acting_as(&viewer)
        .await
        .assert_inertia()
        .has_count("monitors", 4)
        .equals("monitors.0.name", "API")
        .equals("monitors.0.group.name", "Acme")
        .equals("monitors.1.group", json!(null))
        .has_count("groups", 2)
        .equals("groups.0.name", "Acme")
        .equals("group", json!(null))
        .has_count("sections", 3)
        .equals("sections.0.group.name", "Acme")
        .equals("sections.0.monitor_ids", json!([api.id, website.id]))
        .equals("sections.1.group.name", "billing")
        .equals("sections.1.monitor_ids", json!([invoices.id]))
        .equals("sections.2.group", json!(null))
        .equals("sections.2.monitor_ids", json!([backup.id]));

    Ok(())
}

#[laravel::test]
async fn an_installation_without_groups_has_a_single_unnamed_section(app: Application) -> laravel::Result<()> {
    let viewer = User::factory().viewer().create().await?;
    let api = create!(Monitor::factory() { name: "API", status: MonitorStatus::Up }).await?;
    let web = create!(Monitor::factory() { name: "Website", status: MonitorStatus::Up }).await?;

    app.get("/monitors")
        .acting_as(&viewer)
        .await
        .assert_inertia()
        .has_count("groups", 0)
        .has_count("sections", 1)
        .equals("sections.0.group", json!(null))
        .equals("sections.0.status", "up")
        .equals("sections.0.monitor_ids", json!([api.id, web.id]));

    Ok(())
}

/// A group member as (status, paused, under maintenance).
type Member = (MonitorStatus, bool, bool);

#[laravel::test]
async fn a_group_reads_as_its_most_alarming_member(app: Application) -> laravel::Result<()> {
    let viewer = User::factory().viewer().create().await?;
    let cases: [(&str, &[Member], &str); 6] = [
        (
            "a",
            &[(MonitorStatus::Up, false, false), (MonitorStatus::Down, false, false)],
            "down",
        ),
        (
            "b",
            &[(MonitorStatus::Up, false, false), (MonitorStatus::Down, false, true)],
            "maintenance",
        ),
        (
            "c",
            &[
                (MonitorStatus::Up, false, false),
                (MonitorStatus::Down, true, false),
                (MonitorStatus::Pending, false, false),
            ],
            "up",
        ),
        (
            "d",
            &[(MonitorStatus::Pending, false, false), (MonitorStatus::Up, true, false)],
            "pending",
        ),
        (
            "e",
            &[(MonitorStatus::Down, true, false), (MonitorStatus::Up, true, false)],
            "paused",
        ),
        (
            "f",
            &[(MonitorStatus::Down, true, false), (MonitorStatus::Up, false, true)],
            "maintenance",
        ),
    ];
    let window = MaintenanceWindow::factory().create().await?;

    for (name, members, _) in &cases {
        let group = create!(MonitorGroup::factory() { name: *name }).await?;

        for (status, paused, under_maintenance) in members.iter() {
            let monitor = create!(Monitor::factory() {
                status: *status,
                paused: *paused,
                group_id: Some(group.id),
            })
            .await?;

            if *under_maintenance {
                window.monitors().attach(&monitor).await?;
            }
        }
    }

    let response = app.get("/monitors").acting_as(&viewer).await;
    response.assert_inertia().has_count("sections", cases.len());

    for (index, (name, _, status)) in cases.iter().enumerate() {
        response
            .assert_inertia()
            .equals(&format!("sections.{index}.group.name"), *name)
            .equals(&format!("sections.{index}.status"), *status);
    }

    Ok(())
}

#[laravel::test]
async fn the_overview_filters_by_group(app: Application) -> laravel::Result<()> {
    let viewer = User::factory().viewer().create().await?;
    let acme = create!(MonitorGroup::factory() { name: "Acme" }).await?;
    let globex = create!(MonitorGroup::factory() { name: "Globex" }).await?;
    create!(Monitor::factory() { name: "API", group_id: Some(acme.id) }).await?;
    create!(Monitor::factory() { name: "Shop", group_id: Some(globex.id) }).await?;
    create!(Monitor::factory() { name: "Backup" }).await?;

    app.get("/monitors?group=Acme")
        .acting_as(&viewer)
        .await
        .assert_inertia()
        .equals("group", "Acme")
        .has_count("monitors", 1)
        .equals("monitors.0.name", "API")
        .has_count("sections", 1)
        .has_count("groups", 2);

    app.get("/monitors?group=gone")
        .acting_as(&viewer)
        .await
        .assert_inertia()
        .equals("group", json!(null))
        .has_count("monitors", 3);

    Ok(())
}

#[laravel::test]
async fn an_admin_can_pause_and_resume_every_monitor_in_a_group(app: Application) -> laravel::Result<()> {
    app.freeze_second();
    let admin = User::factory().create().await?;
    let acme = create!(MonitorGroup::factory() { name: "Acme" }).await?;
    let later = laravel::now().plus(1.hour());
    let running = create!(Monitor::factory() { group_id: Some(acme.id), next_check_at: later.clone() }).await?;
    let paused = create!(Monitor::factory().paused() { group_id: Some(acme.id), next_check_at: later.clone() }).await?;
    let outsider = Monitor::factory().create().await?;
    let url = format!("/groups/{}/pause", acme.id);

    app.post(&url).acting_as(&admin).from("/").await.assert_redirect_to("/");

    assert!(Monitor::find_or_fail(running.id).await?.paused);
    assert!(Monitor::find_or_fail(paused.id).await?.paused);
    assert!(!Monitor::find_or_fail(outsider.id).await?.paused);

    update_paused(running.id, false).await?;

    app.delete(&url)
        .acting_as(&admin)
        .from("/")
        .await
        .assert_redirect_to("/");

    let running = Monitor::find_or_fail(running.id).await?;
    let paused = Monitor::find_or_fail(paused.id).await?;
    assert!(!running.paused && !paused.paused);
    assert!(running.next_check_at > laravel::now().timestamp());
    assert!(paused.next_check_at <= laravel::now().timestamp());

    Ok(())
}

#[laravel::test]
async fn viewers_cannot_pause_a_group(app: Application) -> laravel::Result<()> {
    let viewer = User::factory().viewer().create().await?;
    let acme = create!(MonitorGroup::factory() { name: "Acme" }).await?;
    let monitor = create!(Monitor::factory() { group_id: Some(acme.id) }).await?;
    let url = format!("/groups/{}/pause", acme.id);

    app.post(&url).acting_as(&viewer).await.assert_forbidden();
    app.delete(&url).acting_as(&viewer).await.assert_forbidden();
    assert!(!Monitor::find_or_fail(monitor.id).await?.paused);

    Ok(())
}

#[laravel::test]
async fn the_groups_page_lists_every_group_with_its_monitor_and_paused_counts(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let acme = create!(MonitorGroup::factory() { name: "Acme" }).await?;
    create!(MonitorGroup::factory() { name: "Unused" }).await?;
    create!(Monitor::factory() { group_id: Some(acme.id) }).await?;
    create!(Monitor::factory().paused() { group_id: Some(acme.id) }).await?;
    Monitor::factory().paused().create().await?;

    app.get("/settings/groups")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .component("settings/Groups")
        .has_count("groups", 2)
        .equals("groups.0.name", "Acme")
        .equals("groups.0.monitors_count", 2)
        .equals("groups.0.paused_count", 1)
        .equals("groups.1.name", "Unused")
        .equals("groups.1.monitors_count", 0);

    Ok(())
}

#[laravel::test]
async fn a_group_can_be_created_and_renamed(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;

    app.post("/settings/groups")
        .acting_as(&admin)
        .json(json!({ "name": " Acme " }))
        .await
        .assert_redirect_to("/settings/groups");

    let group = MonitorGroup::query().first_or_fail().await?;
    assert_eq!(group.name, "Acme");

    app.put(format!("/settings/groups/{}", group.id))
        .acting_as(&admin)
        .json(json!({ "name": "ACME Corp" }))
        .await
        .assert_redirect_to("/settings/groups");
    assert_eq!(MonitorGroup::find_or_fail(group.id).await?.name, "ACME Corp");

    app.put(format!("/settings/groups/{}", group.id))
        .acting_as(&admin)
        .json(json!({ "name": "acme corp" }))
        .await
        .assert_redirect_to("/settings/groups");
    assert_eq!(MonitorGroup::find_or_fail(group.id).await?.name, "acme corp");

    Ok(())
}

#[laravel::test]
async fn group_names_are_unique_regardless_of_case(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    create!(MonitorGroup::factory() { name: "Acme" }).await?;
    let globex = create!(MonitorGroup::factory() { name: "Globex" }).await?;

    app.post("/settings/groups")
        .acting_as(&admin)
        .json(json!({ "name": "ACME" }))
        .await
        .assert_invalid(&["name"]);

    app.put(format!("/settings/groups/{}", globex.id))
        .acting_as(&admin)
        .json(json!({ "name": " acme " }))
        .await
        .assert_invalid(&["name"]);

    app.post("/settings/groups")
        .acting_as(&admin)
        .json(json!({ "name": "x".repeat(65) }))
        .await
        .assert_invalid(&["name"]);

    assert_eq!(MonitorGroup::find_or_fail(globex.id).await?.name, "Globex");
    app.assert_database_count("monitor_groups", 2).await;

    Ok(())
}

#[laravel::test]
async fn deleting_a_group_ungroups_its_monitors_and_keeps_them(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let acme = create!(MonitorGroup::factory() { name: "Acme" }).await?;
    let monitor = create!(Monitor::factory() { group_id: Some(acme.id) }).await?;

    app.delete(format!("/settings/groups/{}", acme.id))
        .acting_as(&admin)
        .await
        .assert_redirect_to("/settings/groups");

    app.assert_model_missing(&acme).await;
    app.assert_model_exists(&monitor).await;
    assert_eq!(Monitor::find_or_fail(monitor.id).await?.group_id, None);

    Ok(())
}

#[laravel::test]
async fn viewers_cannot_manage_groups(app: Application) -> laravel::Result<()> {
    let viewer = User::factory().viewer().create().await?;
    let group = create!(MonitorGroup::factory() { name: "Acme" }).await?;
    let url = format!("/settings/groups/{}", group.id);

    app.get("/settings/groups").acting_as(&viewer).await.assert_forbidden();
    app.post("/settings/groups")
        .acting_as(&viewer)
        .json(json!({ "name": "New" }))
        .await
        .assert_forbidden();
    app.put(&url)
        .acting_as(&viewer)
        .json(json!({ "name": "Renamed" }))
        .await
        .assert_forbidden();
    app.delete(&url).acting_as(&viewer).await.assert_forbidden();

    assert_eq!(MonitorGroup::find_or_fail(group.id).await?.name, "Acme");
    app.assert_database_count("monitor_groups", 1).await;

    Ok(())
}

#[laravel::test]
async fn the_monitor_pickers_know_each_monitors_group(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let acme = create!(MonitorGroup::factory() { name: "Acme" }).await?;
    create!(Monitor::factory() { name: "API", group_id: Some(acme.id) }).await?;
    create!(Monitor::factory() { name: "Backup" }).await?;

    for url in ["/status-pages/create", "/maintenance/create"] {
        app.get(url)
            .acting_as(&admin)
            .await
            .assert_inertia()
            .equals("monitors.0.group", "Acme")
            .equals("monitors.1.group", json!(null));
    }

    Ok(())
}

async fn update_paused(id: Uuid, paused: bool) -> laravel::Result<()> {
    let mut monitor = Monitor::find_or_fail(id).await?;
    laravel::model::update!(monitor { paused }).await?;

    Ok(())
}
