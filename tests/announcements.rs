use app::models::{Announcement, AnnouncementLevel, ApiKey, StatusPage, User};
use laravel::model::create;
use laravel::testing::prelude::*;

async fn token_for(user: &User) -> laravel::Result<String> {
    let token = ApiKey::generate_token();

    create!(ApiKey {
        user,
        name: "CI",
        token_hash: ApiKey::hash(&token),
        token_prefix: ApiKey::prefix(&token),
    })
    .await?;

    Ok(token)
}

#[laravel::test]
async fn a_page_shows_its_open_announcements_newest_first(app: Application) -> laravel::Result<()> {
    let page = create!(StatusPage::factory() { slug: "acme" }).await?;
    let other = StatusPage::factory().create().await?;
    create!(Announcement::factory() {
        status_page: &page,
        title: "Slow checkouts",
        body: "We are looking into it.",
        level: AnnouncementLevel::Warning,
        created_at: laravel::now().minus(1.hour()),
    })
    .await?;
    create!(Announcement::factory() { status_page: &page, title: "Payments are failing" }).await?;
    create!(Announcement::factory().resolved() { status_page: &page, title: "Yesterday" }).await?;
    create!(Announcement::factory() { status_page: &other, title: "Elsewhere" }).await?;

    app.get("/status/acme")
        .await
        .assert_inertia()
        .has_count("status.announcements", 2)
        .equals("status.announcements.0.title", "Payments are failing")
        .equals("status.announcements.0.level", "info")
        .equals("status.announcements.1.body", "We are looking into it.")
        .equals("status.announcements.1.level", "warning")
        .missing("status.announcements.0.id");

    Ok(())
}

#[laravel::test]
async fn an_admin_posts_resolves_and_deletes_announcements(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let page = create!(StatusPage::factory() { slug: "acme" }).await?;
    let url = format!("/status-pages/{}/announcements", page.id);

    // The cached page must not keep showing what was there before...
    app.get("/status/acme")
        .await
        .assert_inertia()
        .has_count("status.announcements", 0);

    app.post(&url)
        .acting_as(&admin)
        .json(json!({ "title": "Payments are failing", "body": "", "level": "critical" }))
        .await
        .assert_redirect();

    let announcement = Announcement::query().first_or_fail().await?;
    assert_eq!(announcement.status_page_id, page.id);
    assert_eq!(announcement.level, AnnouncementLevel::Critical);
    assert_eq!(announcement.body, None);
    app.get("/status/acme")
        .await
        .assert_inertia()
        .has_count("status.announcements", 1);
    app.get(format!("/status-pages/{}/edit", page.id))
        .acting_as(&admin)
        .await
        .assert_inertia()
        .has_count("announcements", 1)
        .equals("announcements.0.title", "Payments are failing");

    app.put(format!("{url}/{}", announcement.id))
        .acting_as(&admin)
        .json(json!({ "title": "Payments are back", "body": "A provider had an outage.", "resolved": true }))
        .await
        .assert_redirect();

    let announcement = Announcement::find_or_fail(announcement.id).await?;
    assert_eq!(announcement.title, "Payments are back");
    assert_eq!(announcement.level, AnnouncementLevel::Critical);
    assert!(announcement.resolved_at.is_some());
    app.get("/status/acme")
        .await
        .assert_inertia()
        .has_count("status.announcements", 0);

    app.delete(format!("{url}/{}", announcement.id))
        .acting_as(&admin)
        .await
        .assert_redirect();
    app.assert_database_count("announcements", 0).await;

    Ok(())
}

#[laravel::test]
async fn announcements_are_out_of_reach_for_viewers_guests_and_other_pages(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let viewer = User::factory().viewer().create().await?;
    let announcement = Announcement::factory().create().await?;
    let other = StatusPage::factory().create().await?;
    let own = format!(
        "/status-pages/{}/announcements/{}",
        announcement.status_page_id, announcement.id
    );
    let foreign = format!("/status-pages/{}/announcements/{}", other.id, announcement.id);
    let form = json!({ "title": "Changed" });

    app.put(&own).json(&form).await.assert_unauthorized();
    app.put(&own).acting_as(&viewer).json(&form).await.assert_forbidden();
    app.put(&foreign).acting_as(&admin).json(&form).await.assert_not_found();
    app.delete(&foreign).acting_as(&admin).await.assert_not_found();
    app.post(format!("/status-pages/{}/announcements", other.id))
        .acting_as(&admin)
        .json(json!({ "title": "" }))
        .await
        .assert_unprocessable();

    assert_ne!(Announcement::find_or_fail(announcement.id).await?.title, "Changed");

    Ok(())
}

#[laravel::test]
async fn the_api_manages_announcements(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let viewer = User::factory().viewer().create().await?;
    let token = token_for(&admin).await?;
    let read_only = token_for(&viewer).await?;
    let page = StatusPage::factory().create().await?;
    let other = StatusPage::factory().create().await?;
    let url = format!("/api/v1/status-pages/{}/announcements", page.id);

    let created = app
        .post(&url)
        .token(&token)
        .json(json!({ "title": "Payments are failing", "level": "critical" }))
        .await;
    created
        .assert_created()
        .assert_json_path("title", "Payments are failing")
        .assert_json_path("level", "critical")
        .assert_json_path("status_page_id", page.id.to_string())
        .assert_json_path("resolved_at", json!(null));
    assert!(created.json().get("status_page").is_none());
    let id = created.json()["id"].as_str().unwrap().to_string();

    app.get(&url)
        .token(&read_only)
        .await
        .assert_ok()
        .assert_json_count(1)
        .assert_json_path("0.id", id.as_str());
    app.get(format!("{url}/{id}")).token(&read_only).await.assert_ok();
    app.get(format!("/api/v1/status-pages/{}/announcements/{id}", other.id))
        .token(&token)
        .await
        .assert_not_found();
    app.post(&url)
        .token(&read_only)
        .json(json!({ "title": "Nope" }))
        .await
        .assert_forbidden();

    app.put(format!("{url}/{id}"))
        .token(&token)
        .json(json!({ "title": "Payments are back", "resolved": true }))
        .await
        .assert_ok()
        .assert_json_path("level", "critical")
        .assert_json_path_where("resolved_at", |resolved_at: Option<String>| resolved_at.is_some());

    app.delete(format!("{url}/{id}"))
        .token(&token)
        .await
        .assert_no_content();
    app.assert_database_count("announcements", 0).await;

    Ok(())
}
