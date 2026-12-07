use app::models::{Monitor, MonitorGroup, Tag, User};
use laravel::model::create;
use laravel::testing::prelude::*;

#[laravel::test]
async fn selected_monitors_are_paused_and_resumed_together(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let admin = User::factory().create().await?;
    let later = laravel::now().plus(1.hour());
    let first = create!(Monitor::factory() { next_check_at: later.clone() }).await?;
    let second = create!(Monitor::factory().paused() { next_check_at: later.clone() }).await?;
    let outsider = Monitor::factory().create().await?;
    let selection = json!({ "monitor_ids": [first.id, second.id] });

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
        .json(json!({ "monitor_ids": [first.id, second.id], "group": "Storefront" }))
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
        .json(json!({ "monitor_ids": [first.id], "group": null }))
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
            .json(json!({ "monitor_ids": [first.id, second.id], "tag": { "name": "Critical" } }))
            .await
            .assert_redirect_to("/");
    }

    assert_eq!(tag_names(&first).await?, ["Critical", "legacy"]);
    assert_eq!(tag_names(&second).await?, ["Critical"]);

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
        .json(json!({ "monitor_ids": [first.id, second.id, "01a23667-f4a3-79b4-9c4d-36eaba60ccf6"] }))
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
        .json(json!({ "monitor_ids": [] }))
        .await
        .assert_invalid(&["monitor_ids"]);

    Ok(())
}

#[laravel::test]
async fn viewers_cannot_act_on_a_selection(app: Application) -> laravel::Result<()> {
    let viewer = User::factory().viewer().create().await?;
    let monitor = Monitor::factory().create().await?;
    let selection = json!({ "monitor_ids": [monitor.id] });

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
        .json(json!({ "monitor_ids": [monitor.id], "group": "Ops" }))
        .await
        .assert_forbidden();
    app.post("/monitor-selection/tags")
        .acting_as(&viewer)
        .json(json!({ "monitor_ids": [monitor.id], "tag": { "name": "ops" } }))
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
