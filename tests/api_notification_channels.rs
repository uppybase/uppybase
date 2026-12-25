use app::models::{ApiKey, ChannelConfig, ChannelKind, NotificationChannel, User};
use laravel::http::client::{self, Request};
use laravel::model::create;
use laravel::testing::prelude::*;

const SECRETS: [&str; 5] = [
    "T1/B1/secret",
    "123:secret-token",
    "hook-secret",
    "hooksecret",
    "user:pass",
];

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

fn assert_no_secrets(body: &str) {
    for secret in SECRETS {
        assert!(!body.contains(secret), "{secret} leaked in {body}");
    }
}

#[laravel::test]
async fn channels_are_listed_without_their_secrets(app: Application) -> laravel::Result<()> {
    let viewer = User::factory().viewer().create().await?;
    let token = token_for(&viewer).await?;
    let configs = [
        (
            "A email",
            ChannelConfig::Email {
                to: "ops@example.com".into(),
            },
        ),
        (
            "B slack",
            ChannelConfig::Slack {
                webhook_url: "https://hooks.slack.com/services/T1/B1/secret".into(),
            },
        ),
        (
            "C telegram",
            ChannelConfig::Telegram {
                bot_token: "123:secret-token".into(),
                chat_id: "-100".into(),
            },
        ),
        (
            "D webhook",
            ChannelConfig::Webhook {
                url: "https://user:pass@hooks.example.com:8443/hook-secret?key=hook-secret".into(),
            },
        ),
    ];

    for (name, config) in configs {
        create!(NotificationChannel::factory().sending_to(config) { name }).await?;
    }

    let list = app.get("/api/v1/notification-channels").token(&token).await;

    list.assert_ok()
        .assert_json_count(4)
        .assert_json_path("0.destination", "ops@example.com")
        .assert_json_path("1.kind", "slack")
        .assert_json_path("1.destination", "hooks.slack.com")
        .assert_json_path("2.destination", "-100")
        .assert_json_path("3.destination", "hooks.example.com:8443")
        .assert_json_missing_path("1.config")
        .assert_json_missing_path("1.webhook_url");
    assert_no_secrets(&list.text());

    for channel in NotificationChannel::all().await? {
        let shown = app
            .get(format!("/api/v1/notification-channels/{}", channel.id))
            .token(&token)
            .await;

        shown.assert_ok().assert_json_path("id", channel.id.to_string());
        assert_no_secrets(&shown.text());
    }

    Ok(())
}

#[laravel::test]
async fn a_channel_can_be_created_without_echoing_its_secret(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let token = token_for(&admin).await?;

    let created = app
        .post("/api/v1/notification-channels")
        .token(&token)
        .json(json!({
            "name": "Ops Telegram",
            "kind": "telegram",
            "bot_token": "123:secret-token",
            "chat_id": "-100",
        }))
        .await;

    created
        .assert_created()
        .assert_json_path("kind", "telegram")
        .assert_json_path("enabled", true)
        .assert_json_path("destination", "-100");
    assert_no_secrets(&created.text());

    let channel = NotificationChannel::query().first_or_fail().await?;
    assert_eq!(
        *channel.config,
        ChannelConfig::Telegram {
            bot_token: "123:secret-token".into(),
            chat_id: "-100".into()
        }
    );
    let stored: String = laravel::db::table("notification_channels")
        .value("config")
        .await?
        .unwrap();
    assert!(!stored.contains("secret-token"));

    app.post("/api/v1/notification-channels")
        .token(&token)
        .json(json!({ "name": "Quiet", "kind": "email", "to": "quiet@example.com", "enabled": false }))
        .await
        .assert_created()
        .assert_json_path("enabled", false);

    Ok(())
}

#[laravel::test]
async fn a_channel_can_be_renamed_and_disabled_without_resending_its_secret(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let token = token_for(&admin).await?;
    let config = ChannelConfig::Slack {
        webhook_url: "https://hooks.slack.com/services/T1/B1/secret".into(),
    };
    let channel = NotificationChannel::factory()
        .sending_to(config.clone())
        .create()
        .await?;
    let url = format!("/api/v1/notification-channels/{}", channel.id);

    let renamed = app
        .put(&url)
        .token(&token)
        .json(json!({ "name": "Renamed", "kind": "slack", "enabled": false }))
        .await;

    renamed
        .assert_ok()
        .assert_json_path("name", "Renamed")
        .assert_json_path("enabled", false)
        .assert_json_path("destination", "hooks.slack.com");
    assert_no_secrets(&renamed.text());

    let channel = NotificationChannel::find_or_fail(channel.id).await?;
    assert_eq!(*channel.config, config);
    assert!(!channel.enabled);

    app.put(&url)
        .token(&token)
        .json(json!({ "name": "Renamed", "kind": "slack" }))
        .await
        .assert_ok()
        .assert_json_path("enabled", false);

    app.put(&url)
        .token(&token)
        .json(
            json!({ "name": "Renamed", "kind": "slack", "webhook_url": "https://hooks.slack.com/services/T2/B2/new" }),
        )
        .await
        .assert_ok();
    assert_eq!(
        *NotificationChannel::find_or_fail(channel.id).await?.config,
        ChannelConfig::Slack {
            webhook_url: "https://hooks.slack.com/services/T2/B2/new".into()
        }
    );

    // A field of another kind says nothing about where this channel sends.
    app.put(&url)
        .token(&token)
        .json(json!({ "name": "Renamed", "kind": "slack", "to": "ops@example.com" }))
        .await
        .assert_ok();
    assert_eq!(
        *NotificationChannel::find_or_fail(channel.id).await?.config,
        ChannelConfig::Slack {
            webhook_url: "https://hooks.slack.com/services/T2/B2/new".into()
        }
    );

    app.put(&url)
        .token(&token)
        .json(json!({ "name": "Renamed", "kind": "email" }))
        .await
        .assert_unprocessable()
        .assert_invalid(&["to"]);
    app.put(&url)
        .token(&token)
        .json(json!({ "name": "Renamed", "kind": "email", "to": "ops@example.com" }))
        .await
        .assert_ok()
        .assert_json_path("kind", "email");

    app.delete(&url).token(&token).await.assert_no_content();
    app.assert_database_count("notification_channels", 0).await;
    app.get(&url).token(&token).await.assert_not_found();

    Ok(())
}

#[laravel::test]
async fn channel_input_is_validated_like_the_form(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let token = token_for(&admin).await?;
    let cases = [
        (json!({ "name": "A", "kind": "slack" }), "webhook_url"),
        (
            json!({ "name": "A", "kind": "discord", "webhook_url": "not a url" }),
            "webhook_url",
        ),
        (json!({ "name": "A", "kind": "email", "to": "nobody" }), "to"),
        (
            json!({ "name": "A", "kind": "telegram", "bot_token": "123:abc" }),
            "chat_id",
        ),
        (json!({ "name": "A", "kind": "webhook" }), "url"),
        (json!({ "name": "A", "kind": "pager" }), "kind"),
        (
            json!({ "name": "", "kind": "webhook", "url": "https://example.com" }),
            "name",
        ),
    ];

    for (body, field) in cases {
        app.post("/api/v1/notification-channels")
            .token(&token)
            .json(body)
            .await
            .assert_unprocessable()
            .assert_invalid(&[field]);
    }

    app.assert_database_count("notification_channels", 0).await;

    Ok(())
}

#[laravel::test]
async fn a_test_notification_reports_delivery_without_leaking_the_destination(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let token = token_for(&admin).await?;
    let channel = NotificationChannel::factory()
        .sending_to(ChannelConfig::Telegram {
            bot_token: "123:secret-token".into(),
            chat_id: "-100".into(),
        })
        .disabled()
        .create()
        .await?;
    let url = format!("/api/v1/notification-channels/{}/test", channel.id);

    let http = client::fake();
    app.post(&url)
        .token(&token)
        .await
        .assert_ok()
        .assert_json_path("delivered", true);
    http.assert_sent(|request: &Request| {
        request.url().contains("/bot123:secret-token/sendMessage") && request.data()["chat_id"] == "-100"
    });

    let _http = client::fake().with("*", 404);
    let refused = app.post(&url).token(&token).await;
    refused.assert_status(502).assert_json_path(
        "message",
        "The test notification could not be delivered: the destination answered with HTTP 404.",
    );
    assert_no_secrets(&refused.text());

    let _http = client::fake().with("*", client::failed_connection());
    let unreachable = app.post(&url).token(&token).await;
    unreachable.assert_status(502).assert_json_path(
        "message",
        "The test notification could not be delivered: the destination could not be reached.",
    );
    assert_no_secrets(&unreachable.text());

    Ok(())
}

#[laravel::test]
async fn viewers_cannot_change_or_test_channels(app: Application) -> laravel::Result<()> {
    let viewer = User::factory().viewer().create().await?;
    let token = token_for(&viewer).await?;
    let http = client::fake();
    let channel = NotificationChannel::factory().create().await?;
    let url = format!("/api/v1/notification-channels/{}", channel.id);
    let body = json!({ "name": "Mine", "kind": "webhook", "url": "https://example.com" });

    app.post("/api/v1/notification-channels")
        .token(&token)
        .json(body.clone())
        .await
        .assert_forbidden();
    app.put(&url).token(&token).json(body).await.assert_forbidden();
    app.delete(&url).token(&token).await.assert_forbidden();
    app.post(format!("{url}/test")).token(&token).await.assert_forbidden();

    http.assert_nothing_sent();
    assert_eq!(
        NotificationChannel::find_or_fail(channel.id).await?.kind,
        ChannelKind::Webhook
    );
    assert_eq!(NotificationChannel::all().await?.len(), 1);

    Ok(())
}

#[laravel::test]
async fn a_channels_limit_and_attempts_are_shown_and_can_be_changed(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let token = token_for(&admin).await?;

    let created = app
        .post("/api/v1/notification-channels")
        .token(&token)
        .json(json!({ "name": "Ops", "kind": "email", "to": "ops@example.com" }))
        .await;
    created
        .assert_created()
        .assert_json_path("rate_limit.count", 30)
        .assert_json_path("rate_limit.window_seconds", 600)
        .assert_json_path("retry_attempts", 3);

    let channel = NotificationChannel::query().first_or_fail().await?;
    let url = format!("/api/v1/notification-channels/{}", channel.id);

    app.put(&url)
        .token(&token)
        .json(json!({
            "name": "Ops",
            "kind": "email",
            "rate_limit": { "count": 5, "window_seconds": 3600 },
            "retry_attempts": 2,
        }))
        .await
        .assert_ok()
        .assert_json_path("rate_limit.count", 5)
        .assert_json_path("rate_limit.window_seconds", 3600)
        .assert_json_path("retry_attempts", 2);

    // Left out, both stay as they are.
    app.put(&url)
        .token(&token)
        .json(json!({ "name": "Renamed", "kind": "email" }))
        .await
        .assert_ok()
        .assert_json_path("rate_limit.count", 5)
        .assert_json_path("retry_attempts", 2);

    app.put(&url)
        .token(&token)
        .json(json!({ "name": "Renamed", "kind": "email", "rate_limit": null }))
        .await
        .assert_ok()
        .assert_json_path("rate_limit", json!(null))
        .assert_json_path("retry_attempts", 2);
    assert_eq!(
        NotificationChannel::find_or_fail(channel.id).await?.rate_limit_count,
        None
    );

    app.get("/api/v1/notification-channels")
        .token(&token)
        .await
        .assert_ok()
        .assert_json_path("0.rate_limit", json!(null))
        .assert_json_path("0.retry_attempts", 2);

    app.put(&url)
        .token(&token)
        .json(json!({
            "name": "Renamed",
            "kind": "email",
            "rate_limit": { "count": 0, "window_seconds": 30 },
            "retry_attempts": 9,
        }))
        .await
        .assert_unprocessable()
        .assert_invalid(&["rate_limit.count", "rate_limit.window_seconds", "retry_attempts"]);

    Ok(())
}

#[laravel::test]
async fn a_channels_backup_is_shown_and_can_be_set_kept_and_taken_away(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let token = token_for(&user).await?;
    let backup = NotificationChannel::factory().create().await?;
    let channel = NotificationChannel::factory().create().await?;
    let url = format!("/api/v1/notification-channels/{}", channel.id);

    app.get(&url)
        .token(&token)
        .await
        .assert_ok()
        .assert_json_path("backup_channel_id", json!(null));

    app.put(&url)
        .token(&token)
        .json(json!({ "name": "Ops", "kind": "webhook", "backup_channel_id": backup.id }))
        .await
        .assert_ok()
        .assert_json_path("backup_channel_id", json!(backup.id));

    // Left out, it stays.
    app.put(&url)
        .token(&token)
        .json(json!({ "name": "Ops", "kind": "webhook" }))
        .await
        .assert_ok()
        .assert_json_path("backup_channel_id", json!(backup.id));

    app.put(&url)
        .token(&token)
        .json(json!({ "name": "Ops", "kind": "webhook", "backup_channel_id": channel.id }))
        .await
        .assert_unprocessable()
        .assert_invalid(&["backup_channel_id"]);

    app.put(&url)
        .token(&token)
        .json(json!({ "name": "Ops", "kind": "webhook", "backup_channel_id": null }))
        .await
        .assert_ok()
        .assert_json_path("backup_channel_id", json!(null));

    Ok(())
}

#[laravel::test]
async fn the_newer_channels_show_only_the_host_they_send_to(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let token = token_for(&admin).await?;
    let cases = [
        (
            json!({ "kind": "gotify", "url": "https://push.test:8443/gotify", "access_token": "hook-secret" }),
            "push.test:8443",
        ),
        (
            json!({ "kind": "mattermost", "webhook_url": "https://chat.test/hooks/hook-secret" }),
            "chat.test",
        ),
        (
            json!({
                "kind": "google_chat",
                "webhook_url": "https://chat.googleapis.com/v1/spaces/A/messages?key=hook-secret&token=hook-secret",
            }),
            "chat.googleapis.com",
        ),
        (
            json!({
                "kind": "pushover",
                "access_token": "hooksecret123456789012345token",
                "user_key": "hooksecret1234567890123456user",
            }),
            "api.pushover.net",
        ),
        (
            json!({
                "kind": "matrix",
                "homeserver": "https://matrix.test",
                "room_id": "!ops:matrix.test",
                "access_token": "hook-secret",
            }),
            "matrix.test",
        ),
        (
            json!({
                "kind": "apprise",
                "url": "https://apprise.test",
                "config_key": "hook-secret",
                "password": "hooksecret",
            }),
            "apprise.test",
        ),
    ];

    for (mut body, destination) in cases {
        body["name"] = json!("Ops");
        let created = app
            .post("/api/v1/notification-channels")
            .token(&token)
            .json(body.clone())
            .await;
        created
            .assert_created()
            .assert_json_path("kind", body["kind"].clone())
            .assert_json_path("destination", destination);
        assert_no_secrets(&created.text());

        let id = NotificationChannel::query().first_or_fail().await?.id;
        let _http = client::fake().with("*", client::response().status(401).body(body.to_string()));
        let refused = app
            .post(format!("/api/v1/notification-channels/{id}/test"))
            .token(&token)
            .await;
        refused.assert_status(502);
        assert_no_secrets(&refused.text());

        // Its name can change without sending the secret again.
        app.put(format!("/api/v1/notification-channels/{id}"))
            .token(&token)
            .json(json!({ "name": "Renamed", "kind": body["kind"] }))
            .await
            .assert_ok()
            .assert_json_path("destination", destination);
        NotificationChannel::query().delete().await?;
    }

    Ok(())
}
