use app::models::{ApiKey, Monitor, StatusPage, User};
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
async fn status_pages_are_listed_with_their_monitors(app: Application) -> laravel::Result<()> {
    let viewer = User::factory().viewer().create().await?;
    let token = token_for(&viewer).await?;
    let page = create!(StatusPage::factory() { name: "Acme", slug: "acme" }).await?;
    create!(StatusPage::factory().unpublished() { name: "Draft" }).await?;
    let api = create!(Monitor::factory() { name: "API" }).await?;
    let web = create!(Monitor::factory() { name: "Website" }).await?;
    page.monitors().attach([&web, &api]).await?;

    app.get("/api/v1/status-pages")
        .token(&token)
        .await
        .assert_ok()
        .assert_json_count(2)
        .assert_json_path("0.name", "Acme")
        .assert_json_path("0.published", true)
        .assert_json_path("0.monitor_ids", json!([api.id, web.id]))
        .assert_json_path_where("0.url", |url: String| url.ends_with("/status/acme"))
        .assert_json_path("1.published", false)
        .assert_json_path("1.monitor_ids", json!([]));

    app.get(format!("/api/v1/status-pages/{}", page.id))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_path("slug", "acme");

    Ok(())
}

#[laravel::test]
async fn a_status_page_can_be_created_updated_and_deleted(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let token = token_for(&admin).await?;
    let api = create!(Monitor::factory() { name: "API" }).await?;
    let web = create!(Monitor::factory() { name: "Website" }).await?;

    let created = app
        .post("/api/v1/status-pages")
        .token(&token)
        .json(json!({
            "name": "Acme status",
            "slug": "Acme",
            "published": true,
            "monitor_ids": [api.id],
        }))
        .await;

    created
        .assert_created()
        .assert_json_path("slug", "acme")
        .assert_json_path("description", json!(null))
        .assert_json_path("theme", "auto")
        .assert_json_path("logo_url", json!(null))
        .assert_json_path(
            "badge_url",
            format!("{}/status/acme/badge.svg", laravel::config().app.url),
        )
        .assert_json_path("monitor_ids", json!([api.id]));

    let page = StatusPage::query().first_or_fail().await?;
    let url = format!("/api/v1/status-pages/{}", page.id);

    app.put(&url)
        .token(&token)
        .json(json!({ "name": "Acme", "slug": "acme", "description": "All systems." }))
        .await
        .assert_ok()
        .assert_json_path("name", "Acme")
        .assert_json_path("description", "All systems.")
        .assert_json_path("published", true)
        .assert_json_path("monitor_ids", json!([api.id]));

    app.put(&url)
        .token(&token)
        .json(json!({ "name": "Acme", "slug": "acme", "published": false, "monitor_ids": [web.id] }))
        .await
        .assert_ok()
        .assert_json_path("published", false)
        .assert_json_path("monitor_ids", json!([web.id]));

    // The order of the ids is the order on the page, and an omitted theme is kept...
    app.put(&url)
        .token(&token)
        .json(json!({
            "name": "Acme",
            "slug": "acme",
            "monitor_ids": [web.id, api.id],
            "theme": "dark",
            "logo_url": "https://cdn.acme.test/logo.svg",
            "footer_text": "Run by Acme",
        }))
        .await
        .assert_ok()
        .assert_json_path("monitor_ids", json!([web.id, api.id]))
        .assert_json_path("theme", "dark")
        .assert_json_path("footer_text", "Run by Acme");

    app.put(&url)
        .token(&token)
        .json(json!({ "name": "Acme", "slug": "acme" }))
        .await
        .assert_ok()
        .assert_json_path("monitor_ids", json!([web.id, api.id]))
        .assert_json_path("theme", "dark")
        .assert_json_path("logo_url", json!(null));

    app.delete(&url).token(&token).await.assert_no_content();
    app.assert_database_count("status_pages", 0).await;
    app.assert_model_exists(&web).await;
    app.get(&url).token(&token).await.assert_not_found();

    Ok(())
}

#[laravel::test]
async fn status_page_input_is_validated_like_the_form(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let token = token_for(&admin).await?;
    let taken = create!(StatusPage::factory() { slug: "taken" }).await?;
    let other = create!(StatusPage::factory() { slug: "other" }).await?;

    let cases = [
        (json!({ "slug": "acme" }), "name"),
        (json!({ "name": "Acme" }), "slug"),
        (json!({ "name": "Acme", "slug": "not a slug" }), "slug"),
        (json!({ "name": "Acme", "slug": "taken" }), "slug"),
        (
            json!({ "name": "Acme", "slug": "acme", "monitor_ids": ["nope"] }),
            "monitor_ids.0",
        ),
    ];

    for (body, field) in cases {
        app.post("/api/v1/status-pages")
            .token(&token)
            .json(body)
            .await
            .assert_unprocessable()
            .assert_invalid(&[field]);
    }

    app.put(format!("/api/v1/status-pages/{}", other.id))
        .token(&token)
        .json(json!({ "name": "Other", "slug": taken.slug }))
        .await
        .assert_unprocessable()
        .assert_invalid(&["slug"]);
    app.put(format!("/api/v1/status-pages/{}", taken.id))
        .token(&token)
        .json(json!({ "name": "Taken", "slug": "taken" }))
        .await
        .assert_ok();

    app.assert_database_count("status_pages", 2).await;

    Ok(())
}

#[laravel::test]
async fn viewers_cannot_change_status_pages(app: Application) -> laravel::Result<()> {
    let viewer = User::factory().viewer().create().await?;
    let token = token_for(&viewer).await?;
    let page = StatusPage::factory().create().await?;
    let url = format!("/api/v1/status-pages/{}", page.id);
    let body = json!({ "name": "Mine", "slug": "mine" });

    app.post("/api/v1/status-pages")
        .token(&token)
        .json(body.clone())
        .await
        .assert_forbidden();
    app.put(&url).token(&token).json(body).await.assert_forbidden();
    app.delete(&url).token(&token).await.assert_forbidden();

    app.assert_model_exists(&page).await;
    app.assert_database_count("status_pages", 1).await;

    Ok(())
}

#[laravel::test]
async fn a_custom_domain_is_validated_like_the_form_and_returned(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let token = token_for(&admin).await?;
    create!(StatusPage::factory() { slug: "taken", custom_domain: "status.taken.test" }).await?;
    let app_host = app::http::middleware::host_of(&laravel::config().app.url);

    for domain in [
        "https://status.acme.test",
        "status.acme.test/path",
        "status.taken.test",
        app_host.as_str(),
    ] {
        app.post("/api/v1/status-pages")
            .token(&token)
            .json(json!({ "name": "Acme", "slug": "acme", "custom_domain": domain }))
            .await
            .assert_unprocessable()
            .assert_invalid(&["custom_domain"]);
    }

    let created = app
        .post("/api/v1/status-pages")
        .token(&token)
        .json(json!({ "name": "Acme", "slug": "acme", "published": true, "custom_domain": "Status.Acme.TEST" }))
        .await;
    created
        .assert_created()
        .assert_json_path("custom_domain", "status.acme.test");

    let id = created.json()["id"].as_str().unwrap().to_string();
    app.get("/").header("host", "status.acme.test").await.assert_ok();

    app.put(format!("/api/v1/status-pages/{id}"))
        .token(&token)
        .json(json!({ "name": "Acme", "slug": "acme" }))
        .await
        .assert_ok()
        .assert_json_path("custom_domain", json!(null));
    app.get("/").header("host", "status.acme.test").await.assert_status(400);

    Ok(())
}

#[laravel::test]
async fn the_api_stays_out_of_reach_on_a_custom_domain(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let token = token_for(&admin).await?;
    create!(StatusPage::factory() { slug: "acme", custom_domain: "status.acme.test" }).await?;
    let host = "status.acme.test";

    for response in [
        app.get("/api/v1/openapi.json").header("host", host).await,
        app.get("/api/v1/monitors").header("host", host).token(&token).await,
        app.patch("/api/v1/monitors").header("host", host).token(&token).await,
        app.get("/api/v1/nope").header("host", host).await,
        app.post("/api/push/nope").header("host", host).await,
    ] {
        response
            .assert_not_found()
            .assert_dont_see("openapi")
            .assert_dont_see("Unauthenticated")
            .assert_header_missing("x-ratelimit-limit");
    }

    Ok(())
}
