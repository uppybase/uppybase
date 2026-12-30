use app::actions::group_holdings::{Holdings, Split};
use app::actions::logs::Event;
use app::automations::catalog::NodeKind;
use app::automations::flows::{self, NewFlow};
use app::automations::templates::Chain;
use app::jobs::DeleteMonitors;
use app::models::{
    ApiKey, FlowOrigin, GroupOffboarding, Label, LogEntry, MaintenanceWindow, ManagedBy, Monitor, MonitorGroup,
    NotificationChannel, PageService, PageSubscriber, Selector, Service, ServiceDependency, ServiceRole,
    ServiceRoleMember, StatusPage, User,
};
use laravel::model::{create, update};
use laravel::str::Uuid;
use laravel::testing::prelude::*;
use laravel::{mail, queue};

async fn group(name: &str) -> laravel::Result<MonitorGroup> {
    create!(MonitorGroup::factory() { name: name }).await
}

async fn monitor(name: &str, group: Option<&MonitorGroup>) -> laravel::Result<Monitor> {
    create!(Monitor::factory() { name: name, group_id: group.map(|group| group.id), alert_all_channels: false }).await
}

async fn service(name: &str, monitors: &[&Monitor]) -> laravel::Result<Service> {
    let service = create!(Service::factory() { name: name }).await?;
    let role = create!(ServiceRole::factory() { service_id: service.id }).await?;

    for monitor in monitors {
        create!(ServiceRoleMember {
            service_role_id: role.id,
            monitor_id: monitor.id
        })
        .await?;
    }

    Ok(service)
}

async fn page(name: &str, monitors: &[&Monitor]) -> laravel::Result<StatusPage> {
    let page = create!(StatusPage::factory() { name: name }).await?;

    for monitor in monitors {
        page.monitors().attach(*monitor).await?;
    }

    Ok(page)
}

async fn channel(name: &str, monitors: &[&Monitor]) -> laravel::Result<NotificationChannel> {
    let channel = create!(NotificationChannel::factory() { name: name }).await?;

    for monitor in monitors {
        monitor.notification_channels().attach(&channel).await?;
    }

    Ok(channel)
}

async fn window(title: &str, monitors: &[&Monitor]) -> laravel::Result<MaintenanceWindow> {
    let window = create!(MaintenanceWindow::factory() { title: title }).await?;

    for monitor in monitors {
        window.monitors().attach(*monitor).await?;
    }

    Ok(window)
}

fn names<'a, T>(split: &'a Split<T>, name: impl Fn(&'a T) -> &'a String) -> (Vec<&'a str>, Vec<&'a str>) {
    (
        split.own.iter().map(|it| name(it).as_str()).collect(),
        split.shared.iter().map(|it| name(it).as_str()).collect(),
    )
}

async fn seen(group: &MonitorGroup) -> laravel::Result<String> {
    Ok(Holdings::of(group).await?.fingerprint())
}

fn url(group: &MonitorGroup) -> String {
    format!("/groups/{}/offboarding", group.id)
}

async fn logged(event: Event) -> laravel::Result<LogEntry> {
    LogEntry::query()
        .filter(LogEntry::event.eq(event.key()))
        .first_or_fail()
        .await
}

async fn is_paused(monitor: &Monitor) -> laravel::Result<bool> {
    Ok(Monitor::find_or_fail(monitor.id).await?.paused)
}

async fn is_published(page: &StatusPage) -> laravel::Result<bool> {
    Ok(StatusPage::find_or_fail(page.id).await?.published)
}

#[laravel::test]
async fn what_others_have_a_part_in_is_not_the_groups_own(_app: Application) -> laravel::Result<()> {
    let acme = group("Acme").await?;
    let globex = group("Globex").await?;
    let shop = monitor("Shop", Some(&acme)).await?;
    let blog = monitor("Blog", Some(&acme)).await?;
    let mail = monitor("Mail", Some(&acme)).await?;
    let database = monitor("Database", Some(&acme)).await?;
    let mut other = monitor("Other", Some(&globex)).await?;

    let own = service("Checkout", &[&shop]).await?;
    service("Mixed", &[&blog, &other]).await?;
    // All its monitors are here, but someone else is down without it.
    let base = service("Hosting", &[&database]).await?;
    let mut their = service("Their shop", &[]).await?;
    update!(their {
        group_id: Some(globex.id)
    })
    .await?;
    create!(ServiceDependency {
        service_id: their.id,
        depends_on_service_id: base.id,
        impact: app::models::Impact::Critical,
    })
    .await?;

    let through_service = page("Acme services", &[]).await?;
    create!(PageService {
        status_page_id: through_service.id,
        service_id: own.id,
        position: 0
    })
    .await?;
    page("Acme", &[&shop, &mail]).await?;
    page("Everyone", &[&shop, &other]).await?;
    page("Globex", &[&other]).await?;
    page("Empty", &[]).await?;

    window("Acme move", &[&shop, &blog]).await?;
    window("Data center", &[&shop, &other]).await?;
    window("Globex move", &[&other]).await?;
    create!(MaintenanceWindow::factory().covering_all() { title: "Everything" }).await?;
    let follows = |groups: &[&MonitorGroup]| Selector {
        groups: Some(
            groups
                .iter()
                .map(|it| Label {
                    id: it.id,
                    name: it.name.clone(),
                })
                .collect(),
        ),
        ..Selector::default()
    };
    create!(MaintenanceWindow::factory() { title: "Weekly", selector: Some(follows(&[&acme])) }).await?;
    create!(MaintenanceWindow::factory() { title: "Yearly", selector: Some(follows(&[&acme, &globex])) }).await?;

    let backup = channel("Backup", &[&mail]).await?;
    channel("Acme phone", &[&shop, &blog]).await?;
    channel("Ops", &[&shop, &other]).await?;
    let mut theirs = channel("Globex phone", &[&other]).await?;
    update!(theirs {
        backup_channel_id: Some(backup.id)
    })
    .await?;
    let named = channel("On call", &[&shop]).await?;
    let mut chain = Chain::default();
    chain.add(
        "trigger",
        NodeKind::MonitorDown,
        Some(json!({ "scope": { "kind": "group", "ids": [acme.id] } })),
    );
    chain.add(
        "notify",
        NodeKind::Notify,
        Some(json!({ "targets": { "kind": "channels", "channel_ids": [named.id] }, "message": null })),
    );
    let mut flow = flows::create(NewFlow {
        name: "Acme alerts".into(),
        graph: chain.into_graph(),
        origin: FlowOrigin::Custom,
        template_key: None,
        created_by: None,
    })
    .await?;
    assert!(flows::publish(&mut flow, None).await?.is_ok());

    let holdings = Holdings::of(&acme).await?;

    assert_eq!(
        names(&holdings.services, |it| &it.name),
        (vec!["Checkout"], vec!["Hosting", "Mixed"])
    );
    assert_eq!(
        names(&holdings.pages, |it| &it.name),
        (vec!["Acme", "Acme services"], vec!["Everyone"])
    );
    let (mut own, mut shared) = names(&holdings.windows, |it| &it.title);
    own.sort_unstable();
    shared.sort_unstable();
    assert_eq!(own, ["Acme move", "Weekly"]);
    assert_eq!(shared, ["Data center", "Everything", "Yearly"]);
    assert_eq!(
        names(&holdings.channels, |it| &it.name),
        (vec!["Acme phone"], vec!["Backup", "On call", "Ops"])
    );
    assert_eq!(holdings.automations.len(), 1);

    update!(other {
        alert_all_channels: true
    })
    .await?;
    assert!(Holdings::of(&acme).await?.channels.own.is_empty());

    Ok(())
}

#[laravel::test]
async fn taking_back_restores_exactly_what_the_first_step_changed(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let acme = group("Acme").await?;
    let shop = monitor("Shop", Some(&acme)).await?;
    let blog = monitor("Blog", Some(&acme)).await?;
    let paused = create!(Monitor::factory().paused() { group_id: acme.id }).await?;
    let going = monitor("Going", Some(&acme)).await?;
    let other = monitor("Other", None).await?;
    let public = page("Acme", &[&shop]).await?;
    let draft = StatusPage::factory().unpublished().create().await?;
    draft.monitors().attach(&shop).await?;
    let shared = page("Everyone", &[&shop, &other]).await?;

    app.post(url(&acme))
        .acting_as(&admin)
        .from("/")
        .json(json!({ "seen": seen(&acme).await? }))
        .await
        .assert_redirect_to("/");

    for monitor in [&shop, &blog, &paused, &going] {
        assert!(is_paused(monitor).await?);
    }
    assert!(!is_paused(&other).await?);
    assert!(!is_published(&public).await? && !is_published(&draft).await?);
    assert!(is_published(&shared).await?);
    assert_eq!(shared.monitors().count().await?, 2);
    let entry = logged(Event::GroupOffboardingStarted).await?;
    assert_eq!(entry.context["count"], 3);
    assert_eq!(entry.context["status_pages"], json!(["Acme"]));

    // Doing it again keeps what the first time changed.
    let late = monitor("Late", Some(&acme)).await?;
    app.post(url(&acme))
        .acting_as(&admin)
        .json(json!({ "seen": seen(&acme).await? }))
        .await;
    // Someone decided to delete this one in the meantime.
    update!(Monitor::query().filter(Monitor::id.eq(going.id)) { deleting: true }).await?;

    app.delete(url(&acme))
        .acting_as(&admin)
        .from("/")
        .await
        .assert_redirect_to("/");

    for monitor in [&shop, &blog, &late] {
        assert!(!is_paused(monitor).await?);
    }
    assert!(is_paused(&paused).await?);
    assert!(Monitor::find_or_fail(going.id).await?.deleting);
    assert!(is_published(&public).await? && !is_published(&draft).await?);
    assert!(!GroupOffboarding::query().exists().await?);
    assert_eq!(logged(Event::GroupOffboardingTakenBack).await?.context["count"], 3);

    app.delete(url(&acme)).acting_as(&admin).await.assert_not_found();

    Ok(())
}

#[laravel::test]
async fn a_group_can_leave_the_status_pages_it_shares(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let acme = group("Acme").await?;
    let shop = monitor("Shop", Some(&acme)).await?;
    let blog = monitor("Blog", Some(&acme)).await?;
    let other = monitor("Other", None).await?;
    let checkout = service("Checkout", &[&blog]).await?;
    let shared = page("Everyone", &[&shop, &other]).await?;
    create!(PageService {
        status_page_id: shared.id,
        service_id: checkout.id,
        position: 0
    })
    .await?;

    app.post(url(&acme))
        .acting_as(&admin)
        .json(json!({ "seen": seen(&acme).await?, "leave_shared_pages": true }))
        .await;
    app.delete(url(&acme)).acting_as(&admin).await;

    let placed: Vec<Uuid> = shared.monitors().get().await?.iter().map(|it| it.id).collect();
    assert_eq!(placed, [other.id]);
    assert!(!PageService::query().exists().await?);
    assert!(is_published(&shared).await?);
    assert_eq!(
        logged(Event::GroupOffboardingStarted).await?.context["shared_pages"],
        json!(["Everyone"])
    );

    Ok(())
}

#[laravel::test]
async fn deleting_takes_what_is_the_groups_own_and_leaves_the_rest(app: Application) -> laravel::Result<()> {
    let mail = mail::fake();
    let admin = User::factory().create().await?;
    let acme = group("Acme").await?;
    let shop = monitor("Shop", Some(&acme)).await?;
    let blog = monitor("Blog", Some(&acme)).await?;
    let other = monitor("Other", None).await?;
    let own_service = service("Checkout", &[&shop]).await?;
    let mixed_service = service("Mixed", &[&blog, &other]).await?;
    let own_page = page("Acme", &[&shop]).await?;
    create!(PageSubscriber::factory() { status_page_id: own_page.id }).await?;
    let shared_page = page("Everyone", &[&shop, &other]).await?;
    let own_window = window("Acme move", &[&shop]).await?;
    let shared_window = window("Data center", &[&shop, &other]).await?;
    let own_channel = channel("Acme phone", &[&shop]).await?;
    let shared_channel = channel("Ops", &[&shop, &other]).await?;
    let complete = format!("{}/completion", url(&acme));

    // Not before the first step.
    app.post(&complete)
        .acting_as(&admin)
        .json(json!({ "seen": seen(&acme).await?, "name": "Acme" }))
        .await
        .assert_invalid(&["offboarding"]);

    app.post(url(&acme))
        .acting_as(&admin)
        .json(json!({ "seen": seen(&acme).await? }))
        .await;

    app.get(url(&acme))
        .acting_as(&admin)
        .await
        .assert_inertia()
        .component("groups/Offboarding")
        .equals("seen", seen(&acme).await?)
        .equals("statusPages.own.0.subscribers", 1)
        .equals("services.shared.0.monitors", 1)
        .equals("offboarding.monitors", 2);

    app.post(&complete)
        .acting_as(&admin)
        .json(json!({ "seen": seen(&acme).await?, "name": "acme" }))
        .await
        .assert_invalid(&["name"]);

    // Not while one is checked again.
    app.delete(format!("/monitors/{}/pause", shop.id))
        .acting_as(&admin)
        .await;
    app.post(&complete)
        .acting_as(&admin)
        .json(json!({ "seen": seen(&acme).await?, "name": "Acme" }))
        .await
        .assert_invalid(&["offboarding"]);
    assert!(Monitor::find(blog.id).await?.is_some());
    app.post(format!("/monitors/{}/pause", shop.id)).acting_as(&admin).await;

    app.post(&complete)
        .acting_as(&admin)
        .json(json!({ "seen": seen(&acme).await?, "name": "Acme" }))
        .await
        .assert_redirect_to("/monitors");

    assert!(MonitorGroup::find(acme.id).await?.is_none());
    assert_eq!(Monitor::query().pluck(Monitor::id).await?, [other.id]);
    assert!(Service::find(own_service.id).await?.is_none());
    assert!(StatusPage::find(own_page.id).await?.is_none());
    assert!(!PageSubscriber::query().exists().await?);
    assert!(MaintenanceWindow::find(own_window.id).await?.is_none());
    assert!(NotificationChannel::find(own_channel.id).await?.is_none());

    assert!(Service::find(mixed_service.id).await?.is_some());
    assert!(is_published(&shared_page).await?);
    assert_eq!(shared_page.monitors().count().await?, 1);
    assert_eq!(shared_window.monitors().count().await?, 1);
    assert!(NotificationChannel::find(shared_channel.id).await?.is_some());
    let entry = logged(Event::GroupOffboarded).await?;
    assert_eq!(entry.subject_name.as_deref(), Some("Acme"));
    assert_eq!(entry.context["count"], 2);
    assert_eq!(entry.context["status_pages"], 1);
    mail.assert_nothing_sent();

    Ok(())
}

#[laravel::test]
async fn a_large_group_is_deleted_by_the_worker(app: Application) -> laravel::Result<()> {
    let queue = queue::fake();
    let admin = User::factory().create().await?;
    let acme = group("Acme").await?;
    for number in 0..11 {
        monitor(&format!("Site {number}"), Some(&acme)).await?;
    }

    app.post(url(&acme))
        .acting_as(&admin)
        .json(json!({ "seen": seen(&acme).await? }))
        .await;
    app.post(format!("{}/completion", url(&acme)))
        .acting_as(&admin)
        .json(json!({ "seen": seen(&acme).await?, "name": "Acme" }))
        .await
        .assert_redirect_to("/monitors");

    queue.assert_pushed::<DeleteMonitors>();
    assert!(MonitorGroup::find(acme.id).await?.is_none());
    let marked = Monitor::query().filter(Monitor::deleting.eq(true) & Monitor::paused.eq(true));
    assert_eq!(marked.count().await?, 11);

    Ok(())
}

#[laravel::test]
async fn nothing_happens_once_the_group_has_other_things_than_were_seen(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let acme = group("Acme").await?;
    let shop = monitor("Shop", Some(&acme)).await?;
    let other = monitor("Other", None).await?;
    let public = page("Acme", &[&shop]).await?;
    let before = seen(&acme).await?;
    // As many things as before, but the page now shows someone else too.
    public.monitors().attach(&other).await?;

    app.post(url(&acme))
        .acting_as(&admin)
        .json(json!({ "seen": before }))
        .await
        .assert_invalid(&["offboarding"]);
    assert!(!is_paused(&shop).await?);

    app.post(url(&acme))
        .acting_as(&admin)
        .json(json!({ "seen": seen(&acme).await? }))
        .await;
    let before = seen(&acme).await?;
    create!(Monitor::factory().paused() { group_id: acme.id }).await?;

    app.post(format!("{}/completion", url(&acme)))
        .acting_as(&admin)
        .json(json!({ "seen": before, "name": "Acme" }))
        .await
        .assert_invalid(&["offboarding"]);
    assert_eq!(Monitor::query().count().await?, 3);
    assert!(MonitorGroup::find(acme.id).await?.is_some());

    Ok(())
}

#[laravel::test]
async fn what_a_tool_keeps_is_counted_by_tool_and_scope(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let acme = group("Acme").await?;
    let by = |tool: &str, scope: Option<&str>| {
        Some(ManagedBy {
            tool: tool.into(),
            scope: scope.map(Into::into),
        })
    };
    let shop = create!(Monitor::factory() { group_id: acme.id, managed_by: by("terraform", Some("acme")) }).await?;
    create!(Monitor::factory() { group_id: acme.id, managed_by: by("ansible", None) }).await?;
    monitor("By hand", Some(&acme)).await?;
    let public = create!(StatusPage::factory() { managed_by: by("terraform", Some("acme")) }).await?;
    public.monitors().attach(&shop).await?;

    app.get(url(&acme)).acting_as(&admin).await.assert_inertia().equals(
        "kept",
        json!([
            { "managed_by": { "tool": "ansible", "scope": null }, "count": 1 },
            { "managed_by": { "tool": "terraform", "scope": "acme" }, "count": 2 },
        ]),
    );

    Ok(())
}

#[laravel::test]
async fn a_viewer_cannot_offboard(app: Application) -> laravel::Result<()> {
    let viewer = User::factory().viewer().create().await?;
    let acme = group("Acme").await?;
    let shop = monitor("Shop", Some(&acme)).await?;
    let body = json!({ "seen": seen(&acme).await?, "name": "Acme" });
    let url = url(&acme);

    app.get(&url).acting_as(&viewer).await.assert_forbidden();
    app.post(&url).acting_as(&viewer).json(&body).await.assert_forbidden();
    app.delete(&url).acting_as(&viewer).await.assert_forbidden();
    app.post(format!("{url}/completion"))
        .acting_as(&viewer)
        .json(&body)
        .await
        .assert_forbidden();
    assert!(!is_paused(&shop).await?);

    Ok(())
}

/// Does the first step for a group and says it did.
async fn begin(app: &Application, admin: &User, group: &MonitorGroup) -> laravel::Result<()> {
    app.post(url(group))
        .acting_as(admin)
        .json(json!({ "seen": seen(group).await? }))
        .await
        .assert_redirect();
    assert!(GroupOffboarding::query().exists().await?);

    Ok(())
}

async fn token(admin: &User) -> laravel::Result<String> {
    let token = ApiKey::generate_token();
    create!(ApiKey {
        user: admin,
        name: "CI",
        token_hash: ApiKey::hash(&token),
        token_prefix: ApiKey::prefix(&token),
    })
    .await?;

    Ok(token)
}

#[laravel::test]
async fn a_group_is_not_deleted_while_it_is_being_offboarded(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let token = token(&admin).await?;
    let acme = group("Acme").await?;
    let shop = monitor("Shop", Some(&acme)).await?;
    begin(&app, &admin, &acme).await?;

    app.delete(format!("/settings/groups/{}", acme.id))
        .acting_as(&admin)
        .await
        .assert_invalid(&["group"]);
    app.delete(format!("/api/v1/groups/{}", acme.id))
        .token(&token)
        .await
        .assert_status(409);
    assert_eq!(Monitor::find_or_fail(shop.id).await?.group_id, Some(acme.id));

    app.delete(url(&acme)).acting_as(&admin).await;
    app.delete(format!("/api/v1/groups/{}", acme.id))
        .token(&token)
        .await
        .assert_no_content();
    assert!(!is_paused(&shop).await?);

    Ok(())
}

#[laravel::test]
async fn what_left_the_group_in_between_is_switched_on_again(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let acme = group("Acme").await?;
    let globex = group("Globex").await?;
    let shop = monitor("Shop", Some(&acme)).await?;
    let mut moved = monitor("Moved", Some(&acme)).await?;
    let mut kept_off = create!(Monitor::factory().paused() { group_id: acme.id }).await?;
    let other = monitor("Other", Some(&globex)).await?;
    let public = page("Acme", &[&shop]).await?;
    begin(&app, &admin, &acme).await?;

    update!(moved {
        group_id: Some(globex.id)
    })
    .await?;
    update!(kept_off {
        group_id: Some(globex.id)
    })
    .await?;
    public.monitors().attach(&other).await?;

    app.get(url(&acme))
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("statusPages.shared.0.published", false)
        .has_count("offboarding.outside.monitors", 1)
        .equals("offboarding.outside.monitors.0.name", "Moved")
        .equals("offboarding.outside.status_pages.0.name", "Acme");
    app.post(format!("{}/completion", url(&acme)))
        .acting_as(&admin)
        .json(json!({ "seen": seen(&acme).await?, "name": "Acme" }))
        .await
        .assert_redirect_to("/monitors");

    assert!(Monitor::find(shop.id).await?.is_none());
    assert!(!is_paused(&moved).await?);
    assert!(is_paused(&kept_off).await?);
    assert!(is_published(&public).await?);

    Ok(())
}

#[laravel::test]
async fn taking_back_leaves_what_someone_chose_since(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let token = token(&admin).await?;
    let acme = group("Acme").await?;
    let by_hand = monitor("By hand", Some(&acme)).await?;
    let by_api = monitor("By API", Some(&acme)).await?;
    let mut by_key = monitor("By key", Some(&acme)).await?;
    update!(by_key { key: Some("by-key") }).await?;
    let in_bulk = monitor("In bulk", Some(&acme)).await?;
    let untouched = monitor("Untouched", Some(&acme)).await?;
    let mut public = page("Acme", &[&by_hand]).await?;
    update!(public { key: Some("acme") }).await?;
    begin(&app, &admin, &acme).await?;

    app.delete(format!("/monitors/{}/pause", by_hand.id))
        .acting_as(&admin)
        .await;
    app.patch(format!("/api/v1/monitors/{}", by_api.id))
        .token(&token)
        .json(json!({ "paused": false }))
        .await
        .assert_ok();
    app.put("/api/v1/monitors/by-key/by-key")
        .token(&token)
        .json(json!({
            "name": "By key",
            "probe": { "type": "http", "url": "https://shop.example.com" },
            "group": "Acme",
            "paused": false,
        }))
        .await
        .assert_ok();
    app.delete("/monitor-selection/pause")
        .acting_as(&admin)
        .json(json!({ "selection": { "monitor_ids": [in_bulk.id] } }))
        .await;
    for published in [true, false] {
        app.put("/api/v1/status-pages/by-key/acme")
            .token(&token)
            .json(json!({ "name": "Acme", "slug": public.slug, "published": published }))
            .await
            .assert_ok();
    }
    for monitor in [&by_hand, &by_api, &by_key, &in_bulk] {
        assert!(!is_paused(monitor).await?, "{}", monitor.name);
        app.post(format!("/monitors/{}/pause", monitor.id))
            .acting_as(&admin)
            .await;
    }

    app.delete(url(&acme)).acting_as(&admin).await;

    for monitor in [&by_hand, &by_api, &by_key, &in_bulk] {
        assert!(is_paused(monitor).await?, "{}", monitor.name);
    }
    assert!(!is_paused(&untouched).await?);
    assert!(!is_published(&public).await?);

    Ok(())
}

#[laravel::test]
async fn resuming_the_whole_group_ends_the_offboarding(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let acme = group("Acme").await?;
    monitor("Shop", Some(&acme)).await?;
    monitor("Blog", Some(&acme)).await?;
    let gone = monitor("Gone", Some(&acme)).await?;
    begin(&app, &admin, &acme).await?;
    gone.delete().await?;

    app.delete(format!("/groups/{}/pause", acme.id)).acting_as(&admin).await;

    assert!(!GroupOffboarding::query().exists().await?);

    Ok(())
}
