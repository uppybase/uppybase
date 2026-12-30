use app::actions::installation;
use app::models::{ApiAccess, ApiKey, User};
use laravel::model::create;
use laravel::rate_limit::TooManyAttempts;
use laravel::storage;
use laravel::testing::prelude::*;

fn with_low_limits() -> Application {
    app::testing::configure()
        .with_env("API_READS_PER_MINUTE", "3")
        .with_env("API_WRITES_PER_MINUTE", "2")
        .create()
}

fn behind_a_proxy() -> Application {
    app::testing::configure()
        .with_env("TRUSTED_PROXIES", "10.0.0.0/8")
        .create()
}

async fn new_key() -> laravel::Result<String> {
    let token = ApiKey::generate_token();

    create!(ApiKey {
        user: &User::factory().create().await?,
        name: "CI",
        token_hash: ApiKey::hash(&token),
        token_prefix: ApiKey::prefix(&token),
        access: ApiAccess::Write,
    })
    .await?;

    Ok(token)
}

#[laravel::test(app = with_low_limits)]
async fn reads_and_writes_are_counted_apart_and_per_key(app: Application) -> laravel::Result<()> {
    let token = new_key().await?;

    for _ in 0..3 {
        app.get("/api/v1/tags").token(&token).await.assert_ok();
    }
    app.get("/api/v1/incidents")
        .token(&token)
        .await
        .assert_status(429)
        .assert_header("x-ratelimit-limit", "3")
        .assert_header("retry-after", "20")
        .assert_error::<TooManyAttempts>();

    for name in ["one", "two"] {
        app.post("/api/v1/tags")
            .token(&token)
            .json(json!({ "name": name }))
            .await
            .assert_created();
    }
    app.post("/api/v1/tags")
        .token(&token)
        .json(json!({ "name": "three" }))
        .await
        .assert_status(429)
        .assert_header("x-ratelimit-limit", "2");

    app.get("/api/v1/tags").token(&new_key().await?).await.assert_ok();

    app.travel(20.seconds());
    app.get("/api/v1/tags").token(&token).await.assert_ok();

    Ok(())
}

#[laravel::test]
async fn an_address_without_a_valid_key_is_slowed_down_but_a_valid_key_is_not(app: Application) -> laravel::Result<()> {
    let token = new_key().await?;

    for attempt in 0..60 {
        let request = app.get("/api/v1/tags").header("accept", "application/json");
        let request = match attempt % 2 {
            0 => request.token("uppy_not-a-real-key"),
            _ => request,
        };
        request.await.assert_unauthorized();
    }

    app.get("/api/v1/tags")
        .token("uppy_not-a-real-key")
        .await
        .assert_status(429)
        .assert_header("retry-after", "1");
    app.get("/api/v1/tags").token(&token).await.assert_ok();
    app.get("/api/v1/tags")
        .token("uppy_not-a-real-key")
        .with_ip([203, 0, 113, 7])
        .await
        .assert_unauthorized();

    Ok(())
}

#[laravel::test(app = behind_a_proxy)]
async fn the_address_is_the_one_a_trusted_proxy_saw(app: Application) -> laravel::Result<()> {
    let refused = async |proxy: [u8; 4], client: &str| {
        app.get("/api/v1/tags")
            .token("uppy_not-a-real-key")
            .with_ip(proxy)
            .header("x-forwarded-for", client)
            .await
    };

    for _ in 0..60 {
        refused([10, 0, 0, 1], "198.51.100.1").await.assert_unauthorized();
    }
    refused([10, 0, 0, 1], "198.51.100.1").await.assert_status(429);
    refused([10, 0, 0, 1], "198.51.100.2").await.assert_unauthorized();

    // Someone who reaches the app directly cannot get a fresh count by naming another address...
    for client in 0..60 {
        refused([203, 0, 113, 7], &format!("198.51.100.{client}"))
            .await
            .assert_unauthorized();
    }
    refused([203, 0, 113, 7], "198.51.100.99").await.assert_status(429);

    Ok(())
}

#[laravel::test]
async fn the_api_says_in_json_that_a_copy_is_running(app: Application) -> laravel::Result<()> {
    let token = new_key().await?;
    let _storage = storage::fake("local")?;
    installation::hold().await?;

    app.get("/api/v1/tags")
        .token(&token)
        .await
        .assert_status(503)
        .assert_header("retry-after", "5")
        .assert_json_path_where("message", |message: String| message.contains("copying"));

    Ok(())
}
