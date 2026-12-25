use app::actions::alerts::Alert;
use app::jobs::SendAlert;
use app::mail::ChannelFailed;
use app::models::{
    AlertDelivery, ChannelConfig, ChannelKind, DeliveryKind, DeliveryStatus, LogEntry, NotificationChannel, User,
};
use laravel::http::client;
use laravel::mail;
use laravel::model::{create, update};
use laravel::testing::prelude::*;

#[laravel::test]
async fn guests_cannot_manage_channels(app: Application) -> laravel::Result<()> {
    User::factory().create().await?;

    app.get("/notifications").await.assert_redirect_to("/login");

    Ok(())
}

#[laravel::test]
async fn the_index_lists_channels_without_their_secrets(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    NotificationChannel::factory()
        .sending_to(ChannelConfig::Telegram {
            bot_token: "123:secret".into(),
            chat_id: "-100".into(),
        })
        .create()
        .await?;

    app.get("/notifications")
        .acting_as(&user)
        .await
        .assert_inertia()
        .component("notifications/Index")
        .has_count("channels", 1)
        .equals("channels.0.kind", "telegram")
        .equals("channels.0.enabled", true)
        .missing("channels.0.config")
        .missing("channels.0.bot_token");

    Ok(())
}

#[laravel::test]
async fn a_channel_can_be_created_and_its_config_is_encrypted(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;

    app.post("/notifications")
        .acting_as(&user)
        .json(json!({
            "name": "Ops Slack",
            "kind": "slack",
            "enabled": true,
            "webhook_url": "https://hooks.slack.com/services/T1/B1/secret",
        }))
        .await
        .assert_redirect_to("/notifications");

    let channel = NotificationChannel::query().first_or_fail().await?;
    assert_eq!(channel.kind, ChannelKind::Slack);
    assert_eq!(
        *channel.config,
        ChannelConfig::Slack {
            webhook_url: "https://hooks.slack.com/services/T1/B1/secret".into()
        }
    );

    let stored: String = laravel::db::table("notification_channels")
        .value("config")
        .await?
        .unwrap();
    assert!(!stored.contains("hooks.slack.com"));

    Ok(())
}

#[laravel::test]
async fn missing_destinations_are_rejected(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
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
        (
            json!({ "name": "", "kind": "webhook", "url": "https://example.com" }),
            "name",
        ),
    ];

    for (form, field) in cases {
        app.post("/notifications")
            .acting_as(&user)
            .json(form)
            .await
            .assert_invalid(&[field]);
    }

    app.assert_database_count("notification_channels", 0).await;

    Ok(())
}

#[laravel::test]
async fn the_edit_page_prefills_the_destination(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let channel = NotificationChannel::factory().create().await?;

    app.get(format!("/notifications/{}/edit", channel.id))
        .acting_as(&user)
        .await
        .assert_inertia()
        .component("notifications/Edit")
        .equals("channel.kind", "webhook")
        .equals("channel.url", "https://hooks.example.com/alerts")
        .missing("channel.type");

    Ok(())
}

#[laravel::test]
async fn a_channel_can_be_updated_and_deleted(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let channel = NotificationChannel::factory().create().await?;
    let url = format!("/notifications/{}", channel.id);

    app.put(&url)
        .acting_as(&user)
        .json(json!({ "name": "On-call", "kind": "email", "enabled": false, "to": "oncall@example.com" }))
        .await
        .assert_redirect_to("/notifications");

    let channel = NotificationChannel::find_or_fail(channel.id).await?;
    assert_eq!(channel.name, "On-call");
    assert!(!channel.enabled);
    assert_eq!(
        *channel.config,
        ChannelConfig::Email {
            to: "oncall@example.com".into()
        }
    );

    app.delete(&url)
        .acting_as(&user)
        .await
        .assert_redirect_to("/notifications");
    app.assert_database_count("notification_channels", 0).await;

    Ok(())
}

#[laravel::test]
async fn sending_a_test_reports_success_or_the_failure(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let channel = NotificationChannel::factory().create().await?;
    let url = format!("/notifications/{}/test", channel.id);

    {
        let http = client::fake();
        app.post(&url).acting_as(&user).await.assert_redirect();
        http.assert_sent_count(1);
    }

    let _http = client::fake().with("*", 500);
    app.post(&url).acting_as(&user).await.assert_redirect();

    Ok(())
}

#[laravel::test]
async fn teams_ntfy_and_pagerduty_channels_can_be_created(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;

    for form in [
        json!({ "name": "Teams", "kind": "teams", "webhook_url": "https://teams.test/workflows/1" }),
        json!({ "name": "Phone", "kind": "ntfy", "topic": "uptime-alerts" }),
        json!({ "name": "On call", "kind": "pagerduty", "routing_key": "R0UTING" }),
    ] {
        app.post("/notifications")
            .acting_as(&user)
            .json(form)
            .await
            .assert_redirect_to("/notifications");
    }

    let phone = NotificationChannel::first_where(NotificationChannel::name.eq("Phone"))
        .await?
        .unwrap();
    assert_eq!(
        *phone.config,
        ChannelConfig::Ntfy {
            url: "https://ntfy.sh".into(),
            topic: "uptime-alerts".into(),
            access_token: None,
        }
    );
    app.assert_database_count("notification_channels", 3).await;

    for form in [
        json!({ "name": "Teams", "kind": "teams" }),
        json!({ "name": "Phone", "kind": "ntfy", "topic": "not a topic" }),
        json!({ "name": "On call", "kind": "pagerduty" }),
    ] {
        app.post("/notifications")
            .acting_as(&user)
            .json(form)
            .await
            .assert_unprocessable();
    }

    Ok(())
}

#[laravel::test]
async fn a_new_channel_gets_the_standard_limit_and_attempts(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;

    app.get("/notifications/create")
        .acting_as(&user)
        .await
        .assert_inertia()
        .equals("channel.rate_limit", json!({ "count": 30, "window_seconds": 600 }))
        .equals("channel.retry_attempts", 3);

    app.post("/notifications")
        .acting_as(&user)
        .json(json!({ "name": "Ops", "kind": "email", "enabled": true, "to": "ops@example.com" }))
        .await
        .assert_redirect_to("/notifications");

    let channel = NotificationChannel::query().first_or_fail().await?;
    assert_eq!(channel.rate_limit_count, Some(30));
    assert_eq!(channel.rate_limit_window_seconds, 600);
    assert_eq!(channel.retry_attempts, 3);

    app.get("/notifications")
        .acting_as(&user)
        .await
        .assert_inertia()
        .equals("channels.0.rate_limit", json!({ "count": 30, "window_seconds": 600 }))
        .equals("channels.0.retry_attempts", 3)
        .missing("channels.0.rate_limit_count");

    Ok(())
}

#[laravel::test]
async fn a_channels_limit_and_attempts_can_be_set_and_the_limit_taken_off(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let form = |extra: serde_json::Value| {
        let mut form = json!({ "name": "Ops", "kind": "email", "enabled": true, "to": "ops@example.com" });
        form.as_object_mut()
            .unwrap()
            .extend(extra.as_object().cloned().unwrap());
        form
    };

    app.post("/notifications")
        .acting_as(&user)
        .json(form(
            json!({ "rate_limit": { "count": 5, "window_seconds": 3600 }, "retry_attempts": 1 }),
        ))
        .await
        .assert_redirect_to("/notifications");

    let channel = NotificationChannel::query().first_or_fail().await?;
    let url = format!("/notifications/{}", channel.id);
    assert_eq!(channel.rate_limit_count, Some(5));
    assert_eq!(channel.rate_limit_window_seconds, 3600);
    assert_eq!(channel.retry_attempts, 1);

    app.get(format!("{url}/edit"))
        .acting_as(&user)
        .await
        .assert_inertia()
        .equals("channel.rate_limit", json!({ "count": 5, "window_seconds": 3600 }))
        .equals("channel.retry_attempts", 1);

    // Leaving both out keeps them.
    app.put(&url)
        .acting_as(&user)
        .json(form(json!({})))
        .await
        .assert_redirect_to("/notifications");
    let channel = NotificationChannel::find_or_fail(channel.id).await?;
    assert_eq!(channel.rate_limit_count, Some(5));
    assert_eq!(channel.retry_attempts, 1);

    app.put(&url)
        .acting_as(&user)
        .json(form(json!({ "rate_limit": null, "retry_attempts": 5 })))
        .await
        .assert_redirect_to("/notifications");
    let channel = NotificationChannel::find_or_fail(channel.id).await?;
    assert_eq!(channel.rate_limit_count, None);
    assert_eq!(channel.retry_attempts, 5);

    app.get(format!("{url}/edit"))
        .acting_as(&user)
        .await
        .assert_inertia()
        .equals("channel.rate_limit", json!(null));

    Ok(())
}

#[laravel::test]
async fn limits_and_attempts_out_of_range_are_rejected(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let cases = [
        (
            json!({ "rate_limit": { "count": 0, "window_seconds": 600 } }),
            "rate_limit.count",
        ),
        (
            json!({ "rate_limit": { "count": 10_001, "window_seconds": 600 } }),
            "rate_limit.count",
        ),
        (
            json!({ "rate_limit": { "count": 30, "window_seconds": 59 } }),
            "rate_limit.window_seconds",
        ),
        (
            json!({ "rate_limit": { "count": 30, "window_seconds": 86_401 } }),
            "rate_limit.window_seconds",
        ),
        (json!({ "retry_attempts": 0 }), "retry_attempts"),
        (json!({ "retry_attempts": 6 }), "retry_attempts"),
    ];

    for (extra, field) in cases {
        let mut form = json!({ "name": "Ops", "kind": "email", "enabled": true, "to": "ops@example.com" });
        form.as_object_mut()
            .unwrap()
            .extend(extra.as_object().cloned().unwrap());

        app.post("/notifications")
            .acting_as(&user)
            .json(form)
            .await
            .assert_invalid(&[field]);
    }

    app.assert_database_count("notification_channels", 0).await;

    Ok(())
}

#[laravel::test]
async fn a_channel_can_fall_back_on_another_and_loses_it_when_that_one_is_deleted(
    app: Application,
) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let mail = create!(NotificationChannel::factory() { name: "Mail" }).await?;
    let slack = create!(NotificationChannel::factory() { name: "Slack" }).await?;
    let url = format!("/notifications/{}", slack.id);
    let form = |backup: serde_json::Value| json!({ "name": "Slack", "kind": "email", "to": "ops@example.com", "backup_channel_id": backup });

    // The form offers every other channel.
    app.get(format!("{url}/edit"))
        .acting_as(&user)
        .await
        .assert_inertia()
        .equals("channel.backup_channel_id", json!(null))
        .equals("backups", json!([{ "id": mail.id, "name": "Mail", "kind": "webhook" }]));

    app.put(&url)
        .acting_as(&user)
        .json(form(json!(mail.id)))
        .await
        .assert_redirect_to("/notifications");
    assert_eq!(
        NotificationChannel::find_or_fail(slack.id).await?.backup_channel_id,
        Some(mail.id)
    );

    app.get(format!("{url}/edit"))
        .acting_as(&user)
        .await
        .assert_inertia()
        .equals("channel.backup_channel_id", json!(mail.id));

    app.delete(format!("/notifications/{}", mail.id))
        .acting_as(&user)
        .await
        .assert_redirect_to("/notifications");
    assert_eq!(
        NotificationChannel::find_or_fail(slack.id).await?.backup_channel_id,
        None
    );

    Ok(())
}

#[laravel::test]
async fn a_channel_cannot_back_itself_up_or_close_a_loop_of_backups(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let mut a = create!(NotificationChannel::factory() { name: "A" }).await?;
    let b = create!(NotificationChannel::factory() { name: "B" }).await?;
    let c = create!(NotificationChannel::factory() { name: "C" }).await?;
    update!(a {
        backup_channel_id: Some(b.id)
    })
    .await?;
    let form = |backup: serde_json::Value| json!({ "name": "Channel", "kind": "email", "to": "ops@example.com", "backup_channel_id": backup });

    for (channel, backup) in [
        (&a, json!(a.id)),
        // A already falls back on B.
        (&b, json!(a.id)),
        (&c, json!(laravel::str::uuid7())),
    ] {
        app.put(format!("/notifications/{}", channel.id))
            .acting_as(&user)
            .json(form(backup))
            .await
            .assert_invalid(&["backup_channel_id"]);
    }

    // B → C → A → B would loop through three.
    update!(NotificationChannel::query().filter(NotificationChannel::id.eq(c.id)) {
        backup_channel_id: Some(a.id)
    })
    .await?;
    app.put(format!("/notifications/{}", b.id))
        .acting_as(&user)
        .json(form(json!(c.id)))
        .await
        .assert_invalid(&["backup_channel_id"]);
    assert_eq!(NotificationChannel::find_or_fail(b.id).await?.backup_channel_id, None);

    Ok(())
}

/// The forms of channels whose destination holds a secret, each with the parts nobody else may see.
fn secret_forms() -> Vec<(serde_json::Value, Vec<&'static str>)> {
    vec![
        (
            json!({ "kind": "slack", "webhook_url": "https://hooks.slack.test/services/slack-secret" }),
            vec!["slack-secret"],
        ),
        (
            json!({ "kind": "teams", "webhook_url": "https://teams.test/workflows/teams-secret?sig=teams-signature" }),
            vec!["teams-secret", "teams-signature"],
        ),
        (
            json!({ "kind": "webhook", "url": "https://user:hook-pass@hooks.test/hook-secret" }),
            vec!["hook-pass", "hook-secret"],
        ),
        (
            json!({ "kind": "telegram", "bot_token": "123:telegram-secret", "chat_id": "-100" }),
            vec!["123:telegram-secret"],
        ),
        (
            json!({ "kind": "ntfy", "topic": "uptime", "access_token": "ntfy-secret" }),
            vec!["ntfy-secret"],
        ),
        (
            json!({ "kind": "pagerduty", "routing_key": "pagerduty-secret" }),
            vec!["pagerduty-secret"],
        ),
        (
            json!({ "kind": "gotify", "url": "https://gotify.test", "access_token": "gotify-secret" }),
            vec!["gotify-secret"],
        ),
        (
            json!({ "kind": "mattermost", "webhook_url": "https://mattermost.test/hooks/mattermost-secret" }),
            vec!["mattermost-secret"],
        ),
        (
            json!({
                "kind": "google_chat",
                "webhook_url": "https://chat.googleapis.com/v1/spaces/AAA/messages?key=google-key&token=google-token",
            }),
            vec!["google-key", "google-token"],
        ),
        (
            json!({
                "kind": "pushover",
                "access_token": "pushoverSecretToken12345678901",
                "user_key": "pushoverSecretUser123456789012",
            }),
            vec!["pushoverSecretToken12345678901", "pushoverSecretUser123456789012"],
        ),
        (
            json!({
                "kind": "matrix",
                "homeserver": "https://matrix.test",
                "room_id": "!ops:matrix.test",
                "access_token": "matrix-secret",
            }),
            vec!["matrix-secret"],
        ),
        (
            json!({
                "kind": "apprise",
                "url": "https://apprise.test",
                "config_key": "apprise-secret",
                "username": "ops",
                "password": "apprise-pass",
            }),
            vec!["apprise-secret", "apprise-pass"],
        ),
    ]
}

fn named(mut form: serde_json::Value, name: &str) -> serde_json::Value {
    form["name"] = json!(name);
    form
}

#[laravel::test]
async fn a_failing_channel_never_shows_its_secrets(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;

    for (form, secrets) in secret_forms() {
        let kind = form["kind"].as_str().unwrap().to_owned();
        app.post("/notifications")
            .acting_as(&user)
            .json(named(form, &kind))
            .await
            .assert_redirect_to("/notifications");
        let channel = NotificationChannel::first_where(NotificationChannel::name.eq(&kind))
            .await?
            .unwrap();
        let hidden = |place: &str, text: &str| {
            for secret in &secrets {
                assert!(!text.contains(secret), "{kind} shows {secret} in {place}: {text}");
            }
        };

        // A service that quotes what it was sent, one part at a time.
        let mut emails = 0;
        for secret in &secrets {
            let _http = client::fake().with("*", client::response().status(400).body(format!("no {secret} here")));

            app.post(format!("/notifications/{}/test", channel.id))
                .acting_as(&user)
                .await
                .assert_redirect();
            let index = app.get("/notifications").acting_as(&user).await;
            hidden("the page after a test", &index.text());

            let mail = mail::fake();
            let delivery = create!(AlertDelivery {
                notification_channel_id: Some(channel.id),
                channel_name: channel.name.clone(),
                channel_kind: channel.kind,
                event: "test",
                kind: DeliveryKind::Alert,
                status: DeliveryStatus::Queued,
                created_at: laravel::now(),
            })
            .await?;
            let job = app
                .job(SendAlert {
                    channel_id: channel.id,
                    alert: Alert::test(),
                    delivery_id: Some(delivery.id),
                })
                .attempt(3)
                .await;
            job.assert_failed();
            hidden("the failed job", &job.error().unwrap().to_string());

            let error = AlertDelivery::find_or_fail(delivery.id).await?.error.unwrap();
            assert!(error.contains("400"), "{error}");
            hidden("the delivery", &error);
            for sent in mail.queued::<ChannelFailed>() {
                hidden("the email to the admins", &sent.text().unwrap());
                emails += 1;
            }
        }
        assert_eq!(emails, 1, "{kind}");

        for entry in LogEntry::query().get().await? {
            hidden("the log", &entry.context.to_string());
        }
    }

    Ok(())
}

#[laravel::test]
async fn a_rejected_form_leaves_no_secrets_in_the_session(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;

    for (form, _) in secret_forms() {
        let fields = form.as_object().unwrap().clone();
        let response = app
            .post("/notifications")
            .acting_as(&user)
            .from("/notifications/create")
            .form(named(form, ""))
            .await;

        response
            .assert_redirect_to("/notifications/create")
            .assert_session_has_input("kind", fields["kind"].as_str().unwrap());
        for field in fields.keys().filter(|field| SECRET_FIELDS.contains(&field.as_str())) {
            response.assert_session_missing_input(field);
        }
    }

    Ok(())
}

const SECRET_FIELDS: [&str; 8] = [
    "webhook_url",
    "url",
    "bot_token",
    "access_token",
    "routing_key",
    "user_key",
    "config_key",
    "password",
];

#[laravel::test]
async fn apprise_refuses_an_incomplete_or_wrong_destination(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let cases = [
        (json!({ "config_key": "ops" }), "url"),
        (json!({ "url": "https://a.test" }), "config_key"),
        (
            json!({ "url": "https://a.test", "config_key": "mailto://user:pass@a.test" }),
            "config_key",
        ),
        (
            json!({ "url": "https://a.test", "config_key": "ops", "tags": "a;b" }),
            "tags",
        ),
        (
            json!({ "url": "https://a.test", "config_key": "ops", "username": "ops" }),
            "password",
        ),
        (
            json!({ "url": "https://a.test", "config_key": "ops", "username": "o:ps", "password": "p" }),
            "username",
        ),
    ];

    for (mut form, field) in cases {
        form["kind"] = json!("apprise");
        app.post("/notifications")
            .acting_as(&user)
            .json(named(form, "Ops"))
            .await
            .assert_invalid(&[field]);
    }

    app.assert_database_count("notification_channels", 0).await;

    Ok(())
}

#[laravel::test]
async fn pushover_and_matrix_refuse_an_incomplete_or_wrong_destination(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let key = "abcdefghijklmnopqrstuvwxyz0123";
    let cases = [
        (json!({ "kind": "pushover", "user_key": key }), "access_token"),
        (json!({ "kind": "pushover", "access_token": key }), "user_key"),
        (
            json!({ "kind": "pushover", "access_token": "short", "user_key": key }),
            "access_token",
        ),
        (
            json!({ "kind": "pushover", "access_token": key, "user_key": format!("{key}4") }),
            "user_key",
        ),
        (
            json!({ "kind": "pushover", "access_token": key, "user_key": key, "device": "my phone" }),
            "device",
        ),
        (
            json!({ "kind": "matrix", "room_id": "!a:b.test", "access_token": "t" }),
            "homeserver",
        ),
        (
            json!({ "kind": "matrix", "homeserver": "https://b.test", "access_token": "t" }),
            "room_id",
        ),
        (
            json!({ "kind": "matrix", "homeserver": "https://b.test", "room_id": "!a:b.test" }),
            "access_token",
        ),
        (
            json!({ "kind": "matrix", "homeserver": "https://b.test", "room_id": "#ops:b.test", "access_token": "t" }),
            "room_id",
        ),
    ];

    for (form, field) in cases {
        app.post("/notifications")
            .acting_as(&user)
            .json(named(form, "Ops"))
            .await
            .assert_invalid(&[field]);
    }
    app.assert_database_count("notification_channels", 0).await;

    // Rooms of the newest version have an ID that names no server.
    app.post("/notifications")
        .acting_as(&user)
        .json(json!({
            "name": "Ops",
            "kind": "matrix",
            "homeserver": "https://b.test",
            "room_id": "!31hneApxJ_1o-63DmFrpeqnkFfWppnzWso1JvH3ogLM",
            "access_token": "t",
        }))
        .await
        .assert_redirect_to("/notifications");

    Ok(())
}

#[laravel::test]
async fn gotify_mattermost_and_google_chat_refuse_an_incomplete_destination(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let cases = [
        (json!({ "kind": "gotify", "access_token": "A1" }), "url"),
        (
            json!({ "kind": "gotify", "url": "https://gotify.test" }),
            "access_token",
        ),
        (json!({ "kind": "mattermost" }), "webhook_url"),
        (json!({ "kind": "google_chat" }), "webhook_url"),
        (
            json!({ "kind": "google_chat", "webhook_url": "https://chat.googleapis.com.evil.test/v1" }),
            "webhook_url",
        ),
    ];

    for (form, field) in cases {
        app.post("/notifications")
            .acting_as(&user)
            .json(named(form, "Ops"))
            .await
            .assert_invalid(&[field]);
    }

    app.assert_database_count("notification_channels", 0).await;

    Ok(())
}
