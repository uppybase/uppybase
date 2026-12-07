use app::models::{Monitor, Tag, TagColor, User};
use laravel::model::create;
use laravel::testing::prelude::*;

fn ping_form(name: &str, tags: serde_json::Value) -> serde_json::Value {
    json!({
        "name": name,
        "kind": "ping",
        "host": "10.0.0.1",
        "interval_seconds": 60,
        "timeout_seconds": 10,
        "tags": tags,
    })
}

async fn tag_names(monitor_id: impl Into<laravel::str::Uuid>) -> laravel::Result<Vec<String>> {
    let monitor = Monitor::find_or_fail(monitor_id.into()).await?;
    let mut names: Vec<String> = monitor.tags().get().await?.into_iter().map(|tag| tag.name).collect();
    names.sort();

    Ok(names)
}

#[laravel::test]
async fn a_monitor_can_be_created_with_new_tags(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;

    app.post("/monitors")
        .acting_as(&user)
        .json(ping_form(
            "Router",
            json!([{ "name": "network", "color": "cyan" }, { "name": " office " }, { "name": "Network" }]),
        ))
        .await
        .assert_redirect_to("/monitors");

    let monitor = Monitor::query().first_or_fail().await?;
    assert_eq!(tag_names(monitor.id).await?, ["network", "office"]);

    let network = Tag::first_where(Tag::name.eq("network")).await?.unwrap();
    assert_eq!(network.color, TagColor::Cyan);
    let office = Tag::first_where(Tag::name.eq("office")).await?.unwrap();
    assert_eq!(office.color, TagColor::for_name("office"));

    Ok(())
}

#[laravel::test]
async fn updating_reuses_existing_tags_and_keeps_unused_ones(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let production = create!(Tag::factory() { name: "production", color: TagColor::Pink }).await?;
    let legacy = create!(Tag::factory() { name: "legacy" }).await?;
    let monitor = Monitor::factory().create().await?;
    let other = Monitor::factory().create().await?;
    monitor.tags().attach(&legacy).await?;
    other.tags().attach(&production).await?;

    app.put(format!("/monitors/{}", monitor.id))
        .acting_as(&user)
        .json(ping_form(
            "Router",
            json!([{ "name": "Production", "color": "orange" }, { "name": "eu" }]),
        ))
        .await
        .assert_redirect_to("/monitors");

    assert_eq!(tag_names(monitor.id).await?, ["eu", "production"]);
    assert_eq!(tag_names(other.id).await?, ["production"]);
    assert_eq!(Tag::find_or_fail(production.id).await?.color, TagColor::Orange);
    app.assert_model_exists(&legacy).await;
    app.assert_database_count("tags", 3).await;

    Ok(())
}

#[laravel::test]
async fn a_form_without_tags_leaves_them_alone_and_too_long_names_are_rejected(
    app: Application,
) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let tag = create!(Tag::factory() { name: "edge" }).await?;
    let monitor = Monitor::factory().create().await?;
    monitor.tags().attach(&tag).await?;

    app.put(format!("/monitors/{}", monitor.id))
        .acting_as(&user)
        .json(json!({
            "name": "Router",
            "kind": "ping",
            "host": "10.0.0.1",
            "interval_seconds": 60,
            "timeout_seconds": 10,
        }))
        .await
        .assert_redirect_to("/monitors");
    assert_eq!(tag_names(monitor.id).await?, ["edge"]);

    app.put(format!("/monitors/{}", monitor.id))
        .acting_as(&user)
        .json(ping_form("Router", json!([{ "name": "x".repeat(33) }])))
        .await
        .assert_invalid(&["tags.0.name"]);

    Ok(())
}

#[laravel::test]
async fn deleting_a_monitor_keeps_its_tags(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let shared = create!(Tag::factory() { name: "shared" }).await?;
    let own = create!(Tag::factory() { name: "own" }).await?;
    let monitor = Monitor::factory().create().await?;
    let other = Monitor::factory().create().await?;
    monitor.tags().attach([&shared, &own]).await?;
    other.tags().attach(&shared).await?;

    app.delete(format!("/monitors/{}", monitor.id))
        .acting_as(&user)
        .await
        .assert_redirect_to("/monitors");

    app.assert_model_exists(&shared).await;
    app.assert_model_exists(&own).await;

    Ok(())
}

#[laravel::test]
async fn the_overview_shows_tags_and_filters_by_one(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let production = create!(Tag::factory() { name: "production", color: TagColor::Pink }).await?;
    let staging = create!(Tag::factory() { name: "staging" }).await?;
    create!(Tag::factory() { name: "unused" }).await?;
    let api = create!(Monitor::factory() { name: "API" }).await?;
    let web = create!(Monitor::factory() { name: "Website" }).await?;
    api.tags().attach([&production, &staging]).await?;
    web.tags().attach(&staging).await?;

    app.get("/monitors")
        .acting_as(&user)
        .await
        .assert_inertia()
        .has_count("monitors", 2)
        .has_count("tags", 2)
        .equals("tags.0.name", "production")
        .equals("tag", json!(null))
        .has_count("monitors.0.tags", 2)
        .equals("monitors.0.tags.0.name", "production")
        .equals("monitors.0.tags.0.color", "pink");

    app.get("/monitors?tag=production")
        .acting_as(&user)
        .await
        .assert_inertia()
        .equals("tag", "production")
        .has_count("monitors", 1)
        .equals("monitors.0.name", "API")
        .has_count("tags", 2);

    app.get("/monitors?tag=gone")
        .acting_as(&user)
        .await
        .assert_inertia()
        .equals("tag", json!(null))
        .has_count("monitors", 2);

    Ok(())
}

#[laravel::test]
async fn the_detail_and_edit_pages_show_the_tags(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let tag = create!(Tag::factory() { name: "database", color: TagColor::Indigo }).await?;
    let monitor = Monitor::factory().create().await?;
    monitor.tags().attach(&tag).await?;

    app.get(format!("/monitors/{}", monitor.id))
        .acting_as(&user)
        .await
        .assert_inertia()
        .has_count("monitor.tags", 1)
        .equals("monitor.tags.0.name", "database")
        .equals("monitor.tags.0.color", "indigo");

    app.get(format!("/monitors/{}/edit", monitor.id))
        .acting_as(&user)
        .await
        .assert_inertia()
        .equals("monitor.tags.0.name", "database")
        .has_count("tagOptions", 1);

    Ok(())
}

#[laravel::test]
async fn the_tags_page_lists_every_tag_with_its_monitor_count(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let production = create!(Tag::factory() { name: "production", color: TagColor::Pink }).await?;
    create!(Tag::factory() { name: "unused" }).await?;
    let api = Monitor::factory().create().await?;
    let web = Monitor::factory().create().await?;
    api.tags().attach(&production).await?;
    web.tags().attach(&production).await?;

    app.get("/settings/tags")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .component("settings/Tags")
        .has_count("tags", 2)
        .equals("tags.0.name", "production")
        .equals("tags.0.color", "pink")
        .equals("tags.0.monitors_count", 2)
        .equals("tags.1.name", "unused")
        .equals("tags.1.monitors_count", 0);

    Ok(())
}

#[laravel::test]
async fn a_tag_can_be_created(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;

    app.post("/settings/tags")
        .acting_as(&admin)
        .json(json!({ "name": " database ", "color": "indigo" }))
        .await
        .assert_redirect_to("/settings/tags");

    let tag = Tag::query().first_or_fail().await?;
    assert_eq!(tag.name, "database");
    assert_eq!(tag.color, TagColor::Indigo);

    Ok(())
}

#[laravel::test]
async fn a_tag_can_be_renamed_and_recolored(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let tag = create!(Tag::factory() { name: "prod", color: TagColor::Blue }).await?;

    app.put(format!("/settings/tags/{}", tag.id))
        .acting_as(&admin)
        .json(json!({ "name": "Production", "color": "blue" }))
        .await
        .assert_redirect_to("/settings/tags");
    assert_eq!(Tag::find_or_fail(tag.id).await?.name, "Production");

    app.put(format!("/settings/tags/{}", tag.id))
        .acting_as(&admin)
        .json(json!({ "name": "production", "color": "orange" }))
        .await
        .assert_redirect_to("/settings/tags");

    let tag = Tag::find_or_fail(tag.id).await?;
    assert_eq!(tag.name, "production");
    assert_eq!(tag.color, TagColor::Orange);

    Ok(())
}

#[laravel::test]
async fn tag_names_are_unique_regardless_of_case(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    create!(Tag::factory() { name: "production" }).await?;
    let staging = create!(Tag::factory() { name: "staging" }).await?;

    app.post("/settings/tags")
        .acting_as(&admin)
        .json(json!({ "name": "Production", "color": "blue" }))
        .await
        .assert_invalid(&["name"]);

    app.put(format!("/settings/tags/{}", staging.id))
        .acting_as(&admin)
        .json(json!({ "name": " PRODUCTION ", "color": "blue" }))
        .await
        .assert_invalid(&["name"]);

    assert_eq!(Tag::find_or_fail(staging.id).await?.name, "staging");
    app.assert_database_count("tags", 2).await;

    Ok(())
}

#[laravel::test]
async fn a_tag_needs_a_known_color_and_a_short_name(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let tag = create!(Tag::factory() { name: "edge" }).await?;

    app.post("/settings/tags")
        .acting_as(&admin)
        .json(json!({ "name": "edge-eu", "color": "red" }))
        .await
        .assert_invalid(&["color"]);

    app.put(format!("/settings/tags/{}", tag.id))
        .acting_as(&admin)
        .json(json!({ "name": "x".repeat(33), "color": "blue" }))
        .await
        .assert_invalid(&["name"]);

    app.assert_database_count("tags", 1).await;

    Ok(())
}

#[laravel::test]
async fn deleting_a_tag_only_detaches_it_from_monitors(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let legacy = create!(Tag::factory() { name: "legacy" }).await?;
    let kept = create!(Tag::factory() { name: "kept" }).await?;
    let monitor = Monitor::factory().create().await?;
    monitor.tags().attach([&legacy, &kept]).await?;

    app.delete(format!("/settings/tags/{}", legacy.id))
        .acting_as(&admin)
        .await
        .assert_redirect_to("/settings/tags");

    app.assert_model_missing(&legacy).await;
    app.assert_model_exists(&monitor).await;
    assert_eq!(tag_names(monitor.id).await?, ["kept"]);

    Ok(())
}

#[laravel::test]
async fn viewers_cannot_manage_tags(app: Application) -> laravel::Result<()> {
    let viewer = User::factory().viewer().create().await?;
    let tag = create!(Tag::factory() { name: "edge" }).await?;
    let url = format!("/settings/tags/{}", tag.id);

    app.get("/settings/tags").acting_as(&viewer).await.assert_forbidden();
    app.post("/settings/tags")
        .acting_as(&viewer)
        .json(json!({ "name": "new", "color": "blue" }))
        .await
        .assert_forbidden();
    app.put(&url)
        .acting_as(&viewer)
        .json(json!({ "name": "renamed", "color": "pink" }))
        .await
        .assert_forbidden();
    app.delete(&url).acting_as(&viewer).await.assert_forbidden();

    let tag = Tag::find_or_fail(tag.id).await?;
    assert_eq!(tag.name, "edge");
    app.assert_database_count("tags", 1).await;

    Ok(())
}
