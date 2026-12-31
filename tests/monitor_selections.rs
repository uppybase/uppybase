use app::actions::logs::Event;
use app::actions::monitor_selections;
use app::jobs::DeleteMonitors;
use app::models::{
    ApiAccess, ApiKey, CronSchedule, LogEntry, ManagedBy, Monitor, MonitorEnvironment, MonitorGroup, MonitorStatus,
    NotificationChannel, Probe, PushProbe, Tag, User,
};
use laravel::model::{create, update};
use laravel::queue;
use laravel::str::Uuid;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;

#[laravel::test]
async fn selected_monitors_are_paused_and_resumed_together(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let admin = User::factory().create().await?;
    let later = laravel::now().plus(1.hour());
    let first = create!(Monitor::factory() { next_check_at: later.clone() }).await?;
    let second = create!(Monitor::factory().paused() { next_check_at: later.clone() }).await?;
    let outsider = Monitor::factory().create().await?;
    let selection = json!({ "selection": { "monitor_ids": [first.id, second.id] } });

    app.post("/monitor-selection/pause")
        .acting_as(&admin)
        .from("/")
        .json(&selection)
        .await
        .assert_redirect_to("/");

    assert!(Monitor::find_or_fail(first.id).await?.paused);
    assert!(Monitor::find_or_fail(second.id).await?.paused);
    assert!(!Monitor::find_or_fail(outsider.id).await?.paused);

    app.delete("/monitor-selection/pause")
        .acting_as(&admin)
        .from("/")
        .json(&selection)
        .await
        .assert_redirect_to("/");

    let first = Monitor::find_or_fail(first.id).await?;
    let second = Monitor::find_or_fail(second.id).await?;
    assert!(!first.paused && !second.paused);
    assert!(first.next_check_at <= laravel::now().timestamp());

    Ok(())
}

#[laravel::test]
async fn selected_monitors_move_into_a_group_or_out_of_one(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let first = Monitor::factory().create().await?;
    let second = Monitor::factory().create().await?;
    let outsider = Monitor::factory().create().await?;

    app.put("/monitor-selection/group")
        .acting_as(&admin)
        .from("/")
        .json(json!({ "selection": { "monitor_ids": [first.id, second.id] }, "group": "Storefront" }))
        .await
        .assert_redirect_to("/");

    let storefront = MonitorGroup::first_where(MonitorGroup::name.eq("Storefront"))
        .await?
        .expect("the group is created");
    assert_eq!(Monitor::find_or_fail(first.id).await?.group_id, Some(storefront.id));
    assert_eq!(Monitor::find_or_fail(second.id).await?.group_id, Some(storefront.id));
    assert_eq!(Monitor::find_or_fail(outsider.id).await?.group_id, None);

    app.put("/monitor-selection/group")
        .acting_as(&admin)
        .from("/")
        .json(json!({ "selection": { "monitor_ids": [first.id] }, "group": null }))
        .await
        .assert_redirect_to("/");

    assert_eq!(Monitor::find_or_fail(first.id).await?.group_id, None);
    assert_eq!(Monitor::find_or_fail(second.id).await?.group_id, Some(storefront.id));

    Ok(())
}

#[laravel::test]
async fn a_tag_is_added_to_selected_monitors_next_to_their_own(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let legacy = create!(Tag::factory() { name: "legacy" }).await?;
    let first = Monitor::factory().create().await?;
    let second = Monitor::factory().create().await?;
    first.tags().attach(&legacy).await?;

    for _ in 0..2 {
        app.post("/monitor-selection/tags")
            .acting_as(&admin)
            .from("/")
            .json(json!({ "selection": { "monitor_ids": [first.id, second.id] }, "tag": { "name": "Critical" } }))
            .await
            .assert_redirect_to("/");
    }

    assert_eq!(tag_names(&first).await?, ["Critical", "legacy"]);
    assert_eq!(tag_names(&second).await?, ["Critical"]);

    Ok(())
}

#[laravel::test]
async fn a_monitor_with_as_many_tags_as_fit_gets_no_more(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let full = Monitor::factory().create().await?;
    let other = Monitor::factory().create().await?;
    for number in 0..20 {
        let tag = create!(Tag::factory() { name: format!("tag-{number}") }).await?;
        full.tags().attach(&tag).await?;
    }

    let selection = json!({ "monitor_ids": [full.id, other.id] });
    send(
        &app,
        &admin,
        "post",
        "tags",
        &json!({ "selection": selection, "tag": { "name": "one-more" } }),
    )
    .await
    .assert_redirect_to("/");

    assert_eq!(tag_names(&full).await?.len(), 20);
    assert_eq!(tag_names(&other).await?, ["one-more"]);

    Ok(())
}

#[laravel::test]
async fn selected_monitors_are_deleted_and_missing_ones_skipped(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let first = Monitor::factory().create().await?;
    let second = Monitor::factory().create().await?;
    let outsider = Monitor::factory().create().await?;

    app.delete("/monitor-selection")
        .acting_as(&admin)
        .from("/")
        .json(json!({ "selection": { "monitor_ids": [first.id, second.id, "01a23667-f4a3-79b4-9c4d-36eaba60ccf6"] } }))
        .await
        .assert_redirect_to("/");

    assert!(Monitor::find(first.id).await?.is_none());
    assert!(Monitor::find(second.id).await?.is_none());
    assert!(Monitor::find(outsider.id).await?.is_some());

    Ok(())
}

#[laravel::test]
async fn an_empty_selection_is_rejected(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;

    app.post("/monitor-selection/pause")
        .acting_as(&admin)
        .json(json!({ "selection": { "monitor_ids": [] } }))
        .await
        .assert_invalid(&["selection"]);

    Ok(())
}

#[laravel::test]
async fn viewers_cannot_act_on_a_selection(app: Application) -> laravel::Result<()> {
    let viewer = User::factory().viewer().create().await?;
    let monitor = Monitor::factory().create().await?;
    let selection = json!({ "selection": { "monitor_ids": [monitor.id] } });

    app.post("/monitor-selection/pause")
        .acting_as(&viewer)
        .json(&selection)
        .await
        .assert_forbidden();
    app.delete("/monitor-selection")
        .acting_as(&viewer)
        .json(&selection)
        .await
        .assert_forbidden();
    app.put("/monitor-selection/group")
        .acting_as(&viewer)
        .json(json!({ "selection": { "monitor_ids": [monitor.id] }, "group": "Ops" }))
        .await
        .assert_forbidden();
    for (method, path, body) in [
        ("put", "environment", json!({ "environment": "Production" })),
        ("put", "interval", json!({ "interval_seconds": 300 })),
        (
            "post",
            "channels",
            json!({ "notification_channel_ids": [], "all_channels": true }),
        ),
        (
            "put",
            "channels",
            json!({ "notification_channel_ids": [], "all_channels": true }),
        ),
        (
            "delete",
            "channels",
            json!({ "notification_channel_ids": [], "all_channels": true }),
        ),
        ("delete", "tags", json!({ "tag": "ops" })),
    ] {
        let mut body = body;
        body["selection"] = selection["selection"].clone();
        send(&app, &viewer, method, path, &body).await.assert_forbidden();
    }

    app.post("/monitor-selection/tags")
        .acting_as(&viewer)
        .json(json!({ "selection": { "monitor_ids": [monitor.id] }, "tag": { "name": "ops" } }))
        .await
        .assert_forbidden();

    let monitor = Monitor::find_or_fail(monitor.id).await?;
    assert!(!monitor.paused);
    assert_eq!(monitor.group_id, None);

    Ok(())
}

async fn tag_names(monitor: &Monitor) -> laravel::Result<Vec<String>> {
    let mut names: Vec<String> = monitor.tags().get().await?.into_iter().map(|tag| tag.name).collect();
    names.sort();

    Ok(names)
}

async fn send(app: &Application, user: &User, method: &str, path: &str, body: &serde_json::Value) -> TestResponse {
    let url = format!("/monitor-selection/{path}");

    match method {
        "post" => app.post(url),
        "put" => app.put(url),
        _ => app.delete(url),
    }
    .acting_as(user)
    .from("/")
    .json(body)
    .await
}

async fn logged(event: Event) -> laravel::Result<Vec<LogEntry>> {
    LogEntry::query().filter(LogEntry::event.eq(event.key())).get().await
}

#[laravel::test]
async fn everything_a_filter_shows_is_changed_without_naming_it(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let client = create!(MonitorGroup::factory() { name: "Client" }).await?;
    let shop = create!(Monitor::factory() { name: "Shop", group_id: client.id }).await?;
    let blog = create!(Monitor::factory() { name: "Blog", group_id: client.id }).await?;
    let elsewhere = create!(Monitor::factory() { name: "Shop elsewhere" }).await?;
    let all = |filter: serde_json::Value, shown: &[Uuid]| json!({ "selection": { "filter": filter, "shown": shown } });

    send(
        &app,
        &admin,
        "post",
        "pause",
        &all(json!({ "group": "Client", "search": "SHOP" }), &[shop.id]),
    )
    .await
    .assert_redirect_to("/");

    assert!(Monitor::find_or_fail(shop.id).await?.paused);
    assert!(!Monitor::find_or_fail(blog.id).await?.paused);
    assert!(!Monitor::find_or_fail(elsewhere.id).await?.paused);

    send(
        &app,
        &admin,
        "delete",
        "pause",
        &all(json!({ "status": "paused" }), &[shop.id]),
    )
    .await
    .assert_redirect_to("/");
    assert!(!Monitor::find_or_fail(shop.id).await?.paused);

    // A name that is gone finds nothing rather than everything...
    send(
        &app,
        &admin,
        "post",
        "pause",
        &all(json!({ "group": "Gone" }), &[shop.id, blog.id, elsewhere.id]),
    )
    .await
    .assert_invalid(&["selection"]);

    Ok(())
}

#[laravel::test]
async fn a_filter_that_shows_other_monitors_by_now_changes_nothing(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let first = Monitor::factory().create().await?;
    let second = create!(Monitor::factory() { status: MonitorStatus::Down }).await?;
    let both = [first.id, second.id];

    for body in [
        // One was down when the list was shown, and by now it is the other one...
        json!({ "selection": { "filter": { "status": "down" }, "shown": [first.id] } }),
        json!({ "selection": { "filter": {}, "shown": [first.id] } }),
        json!({ "selection": { "filter": {} } }),
        json!({ "selection": { "filter": {}, "shown": both, "monitor_ids": [first.id] } }),
    ] {
        send(&app, &admin, "post", "pause", &body)
            .await
            .assert_invalid(&["selection"]);
    }

    assert_eq!(Monitor::query().filter(Monitor::paused.eq(true)).count().await?, 0);

    Ok(())
}

#[laravel::test]
async fn monitors_are_found_by_the_tool_that_keeps_them(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let by = |scope: &str| ManagedBy {
        tool: "terraform".into(),
        scope: Some(scope.into()),
    };
    create!(Monitor::factory() { name: "Production", managed_by: by("production") }).await?;
    create!(Monitor::factory() { name: "Staging", managed_by: by("staging") }).await?;
    let manual = create!(Monitor::factory() { name: "Manual" }).await?;

    for (filter, names) in [
        ("terraform", vec!["Production", "Staging"]),
        ("terraform/staging", vec!["Staging"]),
        ("by%20hand", vec!["Manual"]),
    ] {
        let response = app
            .get(format!("/monitors?managed_by={filter}"))
            .acting_as(&admin)
            .await;
        let page = response.assert_inertia();
        page.has_count("monitors", names.len()).has_count("managers", 2);

        for (index, name) in names.iter().enumerate() {
            page.equals(&format!("monitors.{index}.name"), *name);
        }
    }

    send(
        &app,
        &admin,
        "post",
        "pause",
        &json!({ "selection": { "filter": { "managed_by": "by hand" }, "shown": [manual.id] } }),
    )
    .await
    .assert_redirect_to("/");
    let paused = Monitor::query().filter(Monitor::paused.eq(true)).get().await?;
    assert_eq!(
        paused.iter().map(|monitor| monitor.name.as_str()).collect::<Vec<_>>(),
        ["Manual"]
    );

    Ok(())
}

#[laravel::test]
async fn an_interval_goes_to_the_monitors_it_suits(app: Application) -> laravel::Result<()> {
    app.freeze_second();
    let now = laravel::now().timestamp();
    let later = laravel::now().plus(1.hour()).timestamp();
    let admin = User::factory().create().await?;
    let web =
        create!(Monitor::factory() { name: "Web", interval_seconds: 60, timeout_seconds: 10, next_check_at: later })
            .await?;
    let slow =
        create!(Monitor::factory() { name: "Slow", interval_seconds: 60, timeout_seconds: 45, next_check_at: later })
            .await?;
    let same =
        create!(Monitor::factory() { name: "Same", interval_seconds: 30, timeout_seconds: 10, next_check_at: later })
            .await?;
    let scheduled = create!(Monitor::factory().probing(Probe::Push(PushProbe {
        schedule: Some(CronSchedule {
            expression: "0 3 * * *".into(),
            timezone: "Europe/Amsterdam".into(),
        }),
        ..PushProbe::default()
    })) { name: "Nightly", interval_seconds: 60 })
    .await?;
    let ids = [web.id, slow.id, same.id, scheduled.id];

    let response = send(
        &app,
        &admin,
        "put",
        "interval",
        &json!({ "selection": { "monitor_ids": ids }, "interval_seconds": 30 }),
    )
    .await;
    response.assert_redirect_to("/");

    let web = Monitor::find_or_fail(web.id).await?;
    assert_eq!((web.interval_seconds, web.next_check_at), (30, now));
    assert_eq!(Monitor::find_or_fail(slow.id).await?.interval_seconds, 60);
    assert_eq!(Monitor::find_or_fail(scheduled.id).await?.interval_seconds, 60);
    // One that already had the interval is not checked again for it...
    assert_eq!(Monitor::find_or_fail(same.id).await?.next_check_at, later);

    let entries = logged(Event::MonitorsIntervalChanged).await?;
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].context["count"], 1);
    assert_eq!(entries[0].context["skipped"], 2);

    // A day and longer is only for push monitors...
    send(
        &app,
        &admin,
        "put",
        "interval",
        &json!({ "selection": { "monitor_ids": [web.id] }, "interval_seconds": 172_800 }),
    )
    .await
    .assert_redirect_to("/");
    assert_eq!(Monitor::find_or_fail(web.id).await?.interval_seconds, 30);
    assert_eq!(logged(Event::MonitorsIntervalChanged).await?.len(), 1);

    Ok(())
}

#[laravel::test]
async fn a_push_monitor_gets_the_full_new_interval_to_report(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let now = laravel::now().timestamp();
    let admin = User::factory().create().await?;
    let push = create!(Monitor::factory().push() { interval_seconds: 60, timeout_seconds: 10, next_check_at: now.minus(1.hour()) }).await?;

    send(
        &app,
        &admin,
        "put",
        "interval",
        &json!({ "selection": { "monitor_ids": [push.id] }, "interval_seconds": 172_800 }),
    )
    .await
    .assert_redirect_to("/");

    let push = Monitor::find_or_fail(push.id).await?;
    assert_eq!(push.interval_seconds, 172_800);
    assert!(push.next_check_at >= now.plus(2.days()));

    Ok(())
}

#[laravel::test]
async fn channels_are_added_removed_and_replaced(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let mail = NotificationChannel::factory().create().await?;
    let chat = NotificationChannel::factory().create().await?;
    let choosy = create!(Monitor::factory() { alert_all_channels: false }).await?;
    let everyone = create!(Monitor::factory() { alert_all_channels: true }).await?;
    choosy.notification_channels().attach(&mail).await?;
    let body = |channels: Vec<Uuid>, all: bool| {
        json!({
            "selection": { "monitor_ids": [choosy.id, everyone.id] },
            "notification_channel_ids": channels,
            "all_channels": all,
        })
    };

    send(&app, &admin, "post", "channels", &body(vec![chat.id], false))
        .await
        .assert_redirect_to("/");
    assert_eq!(channels_of(&choosy).await?, sorted([mail.id, chat.id]));
    // It alerts them all already; a choice would make it alert fewer...
    assert!(channels_of(&everyone).await?.is_empty());
    assert!(Monitor::find_or_fail(everyone.id).await?.alert_all_channels);

    send(&app, &admin, "delete", "channels", &body(vec![mail.id], false))
        .await
        .assert_redirect_to("/");
    assert_eq!(channels_of(&choosy).await?, [chat.id]);

    send(&app, &admin, "put", "channels", &body(vec![mail.id], false))
        .await
        .assert_redirect_to("/");
    assert_eq!(channels_of(&choosy).await?, [mail.id]);
    assert_eq!(channels_of(&everyone).await?, [mail.id]);
    assert!(!Monitor::find_or_fail(everyone.id).await?.alert_all_channels);

    send(&app, &admin, "put", "channels", &body(vec![], true))
        .await
        .assert_redirect_to("/");
    assert!(Monitor::find_or_fail(choosy.id).await?.alert_all_channels);

    // Replacing them with nothing would silence every one of them at once...
    send(&app, &admin, "put", "channels", &body(vec![], false))
        .await
        .assert_invalid(&["notification_channel_ids"]);

    Ok(())
}

#[laravel::test]
async fn an_environment_and_a_tag_are_taken_off_again(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let monitor = Monitor::factory().create().await?;
    let own = create!(Tag::factory() { name: "own" }).await?;
    let old = create!(Tag::factory() { name: "old" }).await?;
    monitor.tags().attach(&own).await?;
    monitor.tags().attach(&old).await?;
    let selection = json!({ "monitor_ids": [monitor.id] });

    for _ in 0..2 {
        send(
            &app,
            &admin,
            "put",
            "environment",
            &json!({ "selection": selection, "environment": "Production" }),
        )
        .await
        .assert_redirect_to("/");
        send(
            &app,
            &admin,
            "delete",
            "tags",
            &json!({ "selection": selection, "tag": "old" }),
        )
        .await
        .assert_redirect_to("/");
    }

    let environment = MonitorEnvironment::first_where(MonitorEnvironment::name.eq("Production"))
        .await?
        .expect("the environment is created");
    assert_eq!(
        Monitor::find_or_fail(monitor.id).await?.environment_id,
        Some(environment.id)
    );
    assert_eq!(tag_names(&monitor).await?, ["own"]);
    // The second time there was nothing left to do, so nothing to tell...
    assert_eq!(logged(Event::MonitorsEnvironmentChanged).await?.len(), 1);
    assert_eq!(logged(Event::MonitorsUntagged).await?.len(), 1);

    send(
        &app,
        &admin,
        "put",
        "environment",
        &json!({ "selection": selection, "environment": null }),
    )
    .await
    .assert_redirect_to("/");
    assert_eq!(Monitor::find_or_fail(monitor.id).await?.environment_id, None);

    Ok(())
}

#[laravel::test]
async fn a_large_delete_pauses_at_once_and_deletes_in_the_background(app: Application) -> laravel::Result<()> {
    let queue = queue::fake();
    let admin = User::factory().create().await?;
    let monitors = Monitor::factory().count(11).create().await?;
    let survivor = Monitor::factory().create().await?;
    let ids: Vec<Uuid> = monitors.iter().map(|monitor| monitor.id).collect();

    app.delete("/monitor-selection")
        .acting_as(&admin)
        .from("/")
        .json(json!({ "selection": { "monitor_ids": ids } }))
        .await
        .assert_redirect_to("/");

    assert_eq!(Monitor::query().filter(Monitor::paused.eq(true)).count().await?, 11);
    queue.assert_pushed_where::<DeleteMonitors>(|job| job.monitor_ids.len() == 11);
    assert_eq!(logged(Event::MonitorsDeleted).await?[0].context["count"], 11);

    drop(queue);
    DeleteMonitors { monitor_ids: ids }.dispatch_sync().await?;

    let left = Monitor::query().get().await?;
    assert_eq!(left.iter().map(|monitor| monitor.id).collect::<Vec<_>>(), [survivor.id]);

    Ok(())
}

#[laravel::test]
async fn a_deletion_that_was_lost_is_queued_again(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let queue = queue::fake();
    let monitors = Monitor::factory().count(11).create().await?;
    monitor_selections::delete(&monitors).await?;

    monitor_selections::delete_forgotten().await?;
    queue.assert_pushed_times::<DeleteMonitors>(1);

    app.travel(61.minutes());
    monitor_selections::delete_forgotten().await?;
    queue.assert_pushed_times::<DeleteMonitors>(2);

    Ok(())
}

#[laravel::test]
async fn a_monitor_that_waits_to_be_deleted_can_be_resumed_but_not_be_found_by_its_key(
    app: Application,
) -> laravel::Result<()> {
    let queue = queue::fake();
    let admin = User::factory().create().await?;
    let monitors = Monitor::factory().count(11).create().await?;
    let ids: Vec<Uuid> = monitors.iter().map(|monitor| monitor.id).collect();
    let by = ManagedBy {
        tool: "terraform".into(),
        scope: None,
    };
    let mut keyed = monitors[0].clone();
    update!(keyed {
        key: Some("shop".to_owned()),
        managed_by: Some(by)
    })
    .await?;
    let token = ApiKey::generate_token();
    create!(ApiKey {
        user: &admin,
        name: "CI",
        token_hash: ApiKey::hash(&token),
        token_prefix: ApiKey::prefix(&token),
        access: ApiAccess::Write,
    })
    .await?;

    app.delete("/monitor-selection")
        .acting_as(&admin)
        .from("/")
        .json(json!({ "selection": { "monitor_ids": ids } }))
        .await
        .assert_redirect_to("/");

    let shop = json!({ "name": "Shop", "probe": { "type": "ping", "host": "example.com" } });
    app.put("/api/v1/monitors/by-key/shop")
        .token(&token)
        .json(&shop)
        .await
        .assert_created();
    let doomed = Monitor::find_or_fail(keyed.id).await?;
    assert!(doomed.key.is_none() && doomed.managed_by.is_none());

    // Pausing one that was resumed says nothing about deleting it...
    for (method, path) in [("delete", "pause"), ("post", "pause")] {
        let selection = json!({ "selection": { "monitor_ids": [ids[1]] } });
        send(&app, &admin, method, path, &selection)
            .await
            .assert_redirect_to("/");
    }
    app.delete(format!("/api/v1/monitors/{}/pause", ids[2]))
        .token(&token)
        .await
        .assert_ok();

    drop(queue);
    DeleteMonitors {
        monitor_ids: ids.clone(),
    }
    .dispatch_sync()
    .await?;

    let left = Monitor::query().get().await?;
    let made = left
        .iter()
        .find(|monitor| monitor.key.is_some())
        .expect("the new one stays");
    assert_eq!(
        sorted(left.iter().map(|monitor| monitor.id)),
        sorted([ids[1], ids[2], made.id])
    );

    Ok(())
}

#[laravel::test]
async fn only_what_changed_is_logged_and_counted(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let client = create!(MonitorGroup::factory() { name: "Client" }).await?;
    let inside = create!(Monitor::factory() { name: "Inside", group_id: client.id, paused: true }).await?;
    let outside = create!(Monitor::factory() { name: "Outside" }).await?;
    let both = json!({ "selection": { "monitor_ids": [inside.id, outside.id] } });
    let mut grouped = both.clone();
    grouped["group"] = json!("Client");

    for _ in 0..2 {
        send(&app, &admin, "put", "group", &grouped)
            .await
            .assert_redirect_to("/");
        send(&app, &admin, "post", "pause", &both).await.assert_redirect_to("/");
    }

    for event in [Event::MonitorsGrouped, Event::MonitorsPaused] {
        let entries = logged(event).await?;
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].context["count"], 1);
        assert_eq!(entries[0].context["names"], json!(["Outside"]));
    }

    Ok(())
}

#[laravel::test]
async fn the_channels_to_choose_from_are_for_admins(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let viewer = User::factory().viewer().create().await?;
    create!(NotificationChannel::factory() { name: "Ops" }).await?;

    let page = app.get("/monitors").acting_as(&admin).await.assert_inertia();
    page.reload_only(&["channels"]).await.equals("channels.0.name", "Ops");

    let page = app.get("/monitors").acting_as(&viewer).await.assert_inertia();
    page.reload_only(&["channels"]).await.equals("channels", json!(null));

    Ok(())
}

async fn channels_of(monitor: &Monitor) -> laravel::Result<Vec<Uuid>> {
    let channels = monitor.notification_channels().get().await?;

    Ok(sorted(channels.into_iter().map(|channel| channel.id)))
}

fn sorted(ids: impl IntoIterator<Item = Uuid>) -> Vec<Uuid> {
    let mut ids: Vec<Uuid> = ids.into_iter().collect();
    ids.sort();

    ids
}
