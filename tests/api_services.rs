use app::models::{ApiKey, Monitor, MonitorStatus, Service, User};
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
async fn a_service_is_created_read_changed_and_deleted_over_the_api(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let token = token_for(&admin).await?;
    let web_a = create!(Monitor::factory() { name: "web-a", status: MonitorStatus::Up }).await?;
    let web_b = create!(Monitor::factory() { name: "web-b", status: MonitorStatus::Down }).await?;

    let created = app
        .post("/api/v1/services")
        .token(&token)
        .json(json!({
            "name": "Webshop",
            "roles": [{ "kind": "frontend", "monitors": [{ "id": web_a.id }, { "id": web_b.id }] }],
        }))
        .await
        .assert_created()
        .assert_json_path("name", "Webshop")
        .assert_json_path("status", "at_risk")
        .assert_json_path("roles.0.name", "Front-end")
        .assert_json_path("roles.0.requirement", "redundant")
        .assert_json_path("roles.0.working", 1)
        .assert_json_path("roles.0.monitors.1.status", "down")
        .json();
    let url = format!("/api/v1/services/{}", created["id"].as_str().unwrap());

    app.get("/api/v1/services")
        .token(&token)
        .await
        .assert_ok()
        .assert_json_count(1)
        .assert_json_path("0.name", "Webshop");

    app.put(&url)
        .token(&token)
        .json(json!({
            "name": "Shop",
            "roles": [{
                "id": created["roles"][0]["id"],
                "kind": "frontend",
                "requirement": "all",
                "monitors": [{ "id": web_a.id }, { "id": web_b.id }],
            }],
        }))
        .await
        .assert_ok()
        .assert_json_path("name", "Shop")
        .assert_json_path("status", "down")
        .assert_json_path("roles.0.id", created["roles"][0]["id"].clone())
        .assert_json_path("roles.0.minimum", 2);

    app.post(format!("{url}/pause"))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_path("paused", true);
    assert!(Monitor::find_or_fail(web_a.id).await?.paused);
    app.delete(format!("{url}/pause"))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_path("paused", false);

    app.post(format!("{url}/mute")).token(&token).await.assert_ok();
    assert!(Service::query().first_or_fail().await?.muted_at.is_some());
    app.delete(format!("{url}/mute"))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_path("muted_at", json!(null));

    app.delete(&url).token(&token).await.assert_no_content();
    app.assert_database_count("services", 0).await;
    app.assert_model_exists(&web_a).await;

    Ok(())
}

#[laravel::test]
async fn a_read_only_key_can_list_services_but_not_change_them(app: Application) -> laravel::Result<()> {
    let viewer = User::factory().viewer().create().await?;
    let token = token_for(&viewer).await?;
    let web = Monitor::factory().create().await?;
    let service = Service::factory().create().await?;
    let url = format!("/api/v1/services/{}", service.id);
    let body = json!({ "name": "Shop", "roles": [{ "kind": "api", "monitors": [{ "id": web.id }] }] });

    app.get("/api/v1/services").await.assert_unauthorized();
    app.get(&url).token(&token).await.assert_ok();
    app.post("/api/v1/services")
        .token(&token)
        .json(body.clone())
        .await
        .assert_forbidden();
    app.put(&url).token(&token).json(body).await.assert_forbidden();
    app.delete(&url).token(&token).await.assert_forbidden();
    app.post(format!("{url}/pause")).token(&token).await.assert_forbidden();
    app.post(format!("{url}/mute")).token(&token).await.assert_forbidden();

    app.assert_model_exists(&service).await;

    Ok(())
}

#[laravel::test]
async fn a_service_says_over_the_api_what_it_depends_on_and_why_it_is_down(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let token = token_for(&admin).await?;
    let db = create!(Monitor::factory() { name: "db", status: MonitorStatus::Down }).await?;
    let web = create!(Monitor::factory() { name: "web", status: MonitorStatus::Up }).await?;

    let database = app
        .post("/api/v1/services")
        .token(&token)
        .json(json!({ "name": "Database", "roles": [{ "kind": "database", "monitors": [{ "id": db.id }] }] }))
        .await
        .assert_created()
        .json();
    let webshop = app
        .post("/api/v1/services")
        .token(&token)
        .json(json!({
            "name": "Webshop",
            "roles": [{ "kind": "frontend", "monitors": [{ "id": web.id }] }],
            "depends_on": [{ "id": database["id"] }],
        }))
        .await
        .assert_created()
        .assert_json_path("status", "down")
        .assert_json_path("own_status", "up")
        .assert_json_path("cause.name", "Database")
        .assert_json_path("depends_on.0.name", "Database")
        .assert_json_path("depends_on.0.impact", "critical")
        .json();

    app.get(format!("/api/v1/services/{}", database["id"].as_str().unwrap()))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_path("cause", json!(null))
        .assert_json_path("used_by.0.name", "Webshop");

    app.put(format!("/api/v1/services/{}", database["id"].as_str().unwrap()))
        .token(&token)
        .json(json!({
            "name": "Database",
            "roles": [{ "kind": "database", "monitors": [{ "id": db.id }] }],
            "depends_on": [{ "id": webshop["id"] }],
        }))
        .await
        .assert_unprocessable();

    Ok(())
}
