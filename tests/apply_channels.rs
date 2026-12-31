//! The notification channels of a configuration that is sent as a whole.

mod support;

use app::automations::catalog::NodeKind;
use app::automations::flows::{self, NewFlow};
use app::automations::templates::Chain;
use app::models::{ChannelConfig, FlowOrigin, ManagedBy, Monitor, NotificationChannel};
use laravel::model::{create, update};
use laravel::testing::prelude::*;
use serde_json::Value;
use support::{Client, PREVIEW, actions, changes, document, ours, paths, ping};

#[laravel::test]
async fn a_monitor_that_waits_to_be_deleted_does_not_keep_its_channel(app: Application) -> laravel::Result<()> {
    let client = Client::new(&app).await?;
    client.apply(&channels(json!([mail("a"), mail("b")]))).await;
    let doomed = create!(Monitor::factory() { alert_all_channels: false, paused: true, deleting: true }).await?;
    doomed.notification_channels().attach([channel("b").await?.id]).await?;

    let applied = client.settle(&pruning(channels(json!([mail("a")])), "delete")).await;
    assert_eq!(actions(&applied), [("b", "delete")]);

    Ok(())
}

async fn channel(key: &str) -> laravel::Result<NotificationChannel> {
    NotificationChannel::query()
        .filter(NotificationChannel::key.eq(key))
        .first_or_fail()
        .await
}

fn channels(items: Value) -> Value {
    document(json!({ "notification_channels": items }))
}

fn pruning(mut document: Value, prune: &str) -> Value {
    document["options"] = json!({ "prune": prune });
    document
}

fn mail(key: &str) -> Value {
    json!({ "key": key, "name": key, "kind": "email", "to": format!("{key}@example.com") })
}

/// A channel of every kind, with something in every field.
fn everything() -> Value {
    let token = "a1b2c3d4e5f6a7b8c9d0e1f2a3b4c5";

    json!([
        { "key": "email", "name": "email", "kind": "email", "to": "ops@example.com" },
        { "key": "slack", "name": "slack", "kind": "slack", "webhook_url": "https://hooks.example.com/secret-1" },
        { "key": "discord", "name": "discord", "kind": "discord", "webhook_url": "https://hooks.example.com/secret-2" },
        { "key": "teams", "name": "teams", "kind": "teams", "webhook_url": "https://hooks.example.com/secret-3" },
        { "key": "mattermost", "name": "mattermost", "kind": "mattermost", "webhook_url": "https://hooks.example.com/secret-4" },
        { "key": "google", "name": "google", "kind": "google_chat", "webhook_url": "https://chat.googleapis.com/secret-5" },
        { "key": "webhook", "name": "webhook", "kind": "webhook", "url": "https://hooks.example.com/secret-6" },
        { "key": "telegram", "name": "telegram", "kind": "telegram", "bot_token": "secret-7", "chat_id": "-100" },
        { "key": "pagerduty", "name": "pagerduty", "kind": "pagerduty", "routing_key": "secret-8" },
        { "key": "ntfy", "name": "ntfy", "kind": "ntfy", "topic": "ops", "url": "https://me:secret-9@ntfy.example.com", "access_token": "secret-10" },
        { "key": "gotify", "name": "gotify", "kind": "gotify", "url": "https://gotify.example.com", "access_token": "secret-11" },
        { "key": "pushover", "name": "pushover", "kind": "pushover", "access_token": token, "user_key": token, "device": "phone", "emergency": true },
        { "key": "matrix", "name": "matrix", "kind": "matrix", "homeserver": "https://matrix.example.com", "room_id": "!room", "access_token": "secret-12" },
        { "key": "apprise", "name": "apprise", "kind": "apprise", "url": "https://apprise.example.com", "config_key": "secret-13",
          "tags": "ops, web", "username": "me", "password": "secret-14",
          "enabled": false, "rate_limit": { "count": 5, "window_seconds": 60 }, "retry_attempts": 1, "backup_channel": "email" },
    ])
}

/// The same without anything that nobody can read back.
fn without_secrets() -> Value {
    let mut items = everything();
    for item in items.as_array_mut().unwrap() {
        let is_webhook = item["kind"] == "webhook";
        item.as_object_mut().unwrap().retain(|name, value| match name.as_str() {
            "webhook_url" | "bot_token" | "routing_key" | "access_token" | "user_key" | "config_key" | "password" => {
                false
            }
            "url" if is_webhook => false,
            "url" => {
                *value = json!(value.as_str().unwrap().replace("me:secret-9@", ""));
                true
            }
            _ => true,
        });
    }

    items
}

#[laravel::test]
async fn every_kind_is_made_once_and_its_secrets_are_never_told(app: Application) -> laravel::Result<()> {
    let client = Client::new(&app).await?;

    let applied = client.settle(&channels(everything())).await;
    assert_eq!(applied["summary"]["create"], 14);
    let text = applied.to_string();
    assert!(!text.contains("secret-") && !text.contains("a1b2c3"), "{text}");
    assert_eq!(
        *changes(&applied, "slack"),
        json!([
            { "field": "name", "from": null, "to": "slack" },
            { "field": "kind", "from": null, "to": "slack" },
            { "field": "webhook_url", "secret": true },
        ])
    );
    assert!(changes(&applied, "ntfy").as_array().unwrap().contains(&json!(
        { "field": "url", "from": null, "to": "https://ntfy.example.com" }
    )));

    let apprise = channel("apprise").await?;
    assert!(!apprise.enabled);
    assert_eq!(apprise.backup_channel_id, Some(channel("email").await?.id));
    assert_eq!((apprise.rate_limit_count, apprise.retry_attempts), (Some(5), 1));
    assert_eq!(apprise.managed_by, Some(ours()));
    app.assert_database_count("log_entries", 15).await;

    // What nobody can read back is kept when it is left out, also a login in an address...
    let again = client.settle(&channels(without_secrets())).await;
    assert_eq!(again["changed"], false, "{again}");
    let ChannelConfig::Ntfy { url, access_token, .. } = &*channel("ntfy").await?.config else {
        panic!("not a topic");
    };
    assert_eq!(url, "https://me:secret-9@ntfy.example.com");
    assert_eq!(access_token.as_deref(), Some("secret-10"));

    Ok(())
}

#[laravel::test]
async fn a_change_is_told_by_what_may_be_shown_of_it(app: Application) -> laravel::Result<()> {
    let client = Client::new(&app).await?;
    client.apply(&channels(everything())).await;

    let mut items = without_secrets();
    items[1]["webhook_url"] = json!("https://hooks.example.com/secret-15");
    items[7]["chat_id"] = json!("-200");
    items[9]["access_token"] = json!(null);
    items[13]["rate_limit"] = json!(null);
    items[13]["enabled"] = json!(true);
    items[13]["backup_channel"] = json!("ntfy");
    let applied = client.settle(&channels(items)).await;

    assert_eq!(
        *changes(&applied, "slack"),
        json!([{ "field": "webhook_url", "secret": true }])
    );
    assert_eq!(
        *changes(&applied, "telegram"),
        json!([{ "field": "chat_id", "from": "-100", "to": "-200" }])
    );
    assert_eq!(
        *changes(&applied, "ntfy"),
        json!([{ "field": "access_token", "secret": true }])
    );
    assert_eq!(
        *changes(&applied, "apprise"),
        json!([
            { "field": "rate_limit", "from": { "count": 5, "window_seconds": 60 }, "to": null },
            { "field": "backup_channel", "from": "email", "to": "ntfy" },
            { "field": "enabled", "from": false, "to": true },
        ])
    );
    let ChannelConfig::Ntfy { access_token: None, .. } = &*channel("ntfy").await?.config else {
        panic!("still has a token");
    };

    // Leaving the limit out gives the standard one back...
    let mut items = without_secrets();
    items[13].as_object_mut().unwrap().remove("rate_limit");
    client.settle(&channels(items)).await;
    assert_eq!(channel("apprise").await?.rate_limit_count, Some(30));

    Ok(())
}

#[laravel::test]
async fn a_secret_does_not_go_elsewhere_without_being_sent_again(app: Application) -> laravel::Result<()> {
    let client = Client::new(&app).await?;
    client.apply(&channels(everything())).await;

    let mut items = without_secrets();
    items[9]["url"] = json!("https://elsewhere.example.com");
    items[10]["url"] = json!("https://elsewhere.example.com");
    items[12]["homeserver"] = json!("https://elsewhere.example.com");
    items[13]["username"] = json!("you");
    let refusal = client.refused(422, "invalid_document", &channels(items)).await;
    assert_eq!(
        paths(&refusal),
        [
            "notification_channels[9].access_token",
            "notification_channels[10].access_token",
            "notification_channels[12].access_token",
            "notification_channels[13].password",
        ]
    );

    Ok(())
}

#[laravel::test]
async fn a_read_key_learns_nothing_about_an_address(app: Application) -> laravel::Result<()> {
    let client = Client::new(&app).await?;
    client.apply(&channels(everything())).await;

    let mut wrong = everything().to_string();
    for (secret, other) in [("secret-", "wrong-"), ("a1b2c3", "c1b2c3")] {
        wrong = wrong.replace(secret, other);
    }
    let wrong: Value = serde_json::from_str(&wrong)?;
    let guess = async |items: Value| {
        let answer = client.send(PREVIEW, &client.read, &channels(items)).await;

        answer.assert_ok().text().to_owned()
    };
    let right = guess(everything()).await;
    assert_eq!(right, guess(wrong).await);

    let answer: Value = serde_json::from_str(&right)?;
    assert_eq!(answer["changed"], false);
    let ntfy = answer["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["key"] == "ntfy");
    assert_eq!(ntfy.unwrap()["secrets_not_compared"], json!(["access_token", "url"]));

    // Whoever does not know a secret can say that there is one, and only in a preview...
    let mut items = everything();
    items[1]["webhook_url"] = json!({ "$secret": "unknown" });
    items[11]["user_key"] = json!({ "$secret": "unknown" });
    let answer = client.preview(&channels(items.clone())).await;
    assert_eq!(answer["changed"], false);
    assert_eq!(answer["items"][1]["secrets_not_compared"], json!(["webhook_url"]));
    let refusal = client.send(support::APPLY, &client.write, &channels(items)).await;
    assert_eq!(refusal.assert_status(422).json()["code"], "secret_unknown");

    Ok(())
}

#[laravel::test]
async fn a_new_channel_can_be_named_by_what_comes_before_it(app: Application) -> laravel::Result<()> {
    let client = Client::new(&app).await?;
    let mut first = mail("first");
    first["backup_channel"] = json!("second");
    let mut monitor = ping("shop");
    monitor["notification_channels"] = json!(["second"]);
    let mut both = channels(json!([first, mail("second")]));
    both["monitors"] = json!([monitor]);

    let applied = client.settle(&both).await;
    let second = channel("second").await?;
    assert_eq!(channel("first").await?.backup_channel_id, Some(second.id));
    let shop = Monitor::query().first_or_fail().await?;
    assert_eq!(shop.notification_channels().first_or_fail().await?.id, second.id);
    assert!(changes(&applied, "shop").as_array().unwrap().contains(&json!(
        { "field": "notification_channels", "from": null, "to": ["second"] }
    )));

    // Trading places is no circle, as only what comes of it counts...
    let mut second = mail("second");
    second["backup_channel"] = json!("first");
    client.settle(&channels(json!([mail("first"), second.clone()]))).await;

    let mut first = mail("first");
    first["backup_channel"] = json!("second");
    let mut own = mail("own");
    own["backup_channel"] = json!("own");
    let mut lost = mail("lost");
    lost["backup_channel"] = json!("nowhere");
    let refusal = client
        .refused(422, "invalid_document", &channels(json!([first, second, own, lost])))
        .await;
    assert_eq!(
        paths(&refusal),
        [
            "notification_channels[3].backup_channel",
            "notification_channels[0].backup_channel",
            "notification_channels[1].backup_channel",
            "notification_channels[2].backup_channel",
        ]
    );

    Ok(())
}

#[laravel::test]
async fn every_mistake_is_told_with_its_place(app: Application) -> laravel::Result<()> {
    let client = Client::new(&app).await?;
    let mut wrong = channels(json!([
        { "key": "a", "name": "a", "kind": "email", "to": "nobody", "webhook_url": "https://example.com" },
        { "key": "b", "name": "b", "kind": "slack" },
        { "key": "c", "name": "c", "kind": "pager" },
        { "key": "d", "name": "d", "kind": "ntfy", "topic": "a b", "url": "ftp://example.com" },
        { "key": "e", "name": "e", "kind": "google_chat", "webhook_url": "https://example.com" },
        { "key": "f", "name": "f", "kind": "webhook", "url": 5, "rate_limit": { "count": 0 }, "retry_attempts": 9 },
    ]));
    wrong["defaults"] = json!({ "notification_channels": { "name": "x", "retry_attempts": "3" } });
    let refusal = client.refused(422, "invalid_document", &wrong).await;
    assert_eq!(
        paths(&refusal),
        [
            "defaults.notification_channels.name",
            "defaults.notification_channels.retry_attempts",
            "notification_channels[0].to",
            "notification_channels[0].webhook_url",
            "notification_channels[2].kind",
            "notification_channels[3].url",
            "notification_channels[3].topic",
            "notification_channels[5].rate_limit.count",
            "notification_channels[5].rate_limit.window_seconds",
            "notification_channels[5].retry_attempts",
            "notification_channels[5].url",
        ]
    );

    // A default for other kinds of channels is no mistake...
    let mut right = channels(json!([{ "key": "b", "name": "b", "kind": "email", "to": "b@example.com" }]));
    right["defaults"] =
        json!({ "notification_channels": { "webhook_url": "https://example.com", "rate_limit": null } });
    client.settle(&right).await;
    assert_eq!(channel("b").await?.rate_limit_count, None);

    let missing = channels(json!([
        { "key": "s", "name": "s", "kind": "slack" },
        { "key": "p", "name": "p", "kind": "pushover", "access_token": "short", "user_key": "short" },
    ]));
    let refusal = client.refused(422, "invalid_document", &missing).await;
    assert_eq!(
        paths(&refusal),
        [
            "notification_channels[0].webhook_url",
            "notification_channels[1].access_token"
        ]
    );

    Ok(())
}

#[laravel::test]
async fn a_channel_that_was_switched_off_comes_back_with_the_document(app: Application) -> laravel::Result<()> {
    let client = Client::new(&app).await?;
    let all = channels(json!([mail("a"), mail("b"), mail("c")]));
    let only_a = pruning(channels(json!([mail("a")])), "pause");
    client.apply(&all).await;
    let mut by_hand = channel("c").await?;
    update!(by_hand { enabled: false }).await?;

    let applied = client.apply(&only_a).await;
    assert_eq!(actions(&applied), [("b", "disable"), ("c", "orphaned")]);
    assert_eq!(applied["summary"]["prune"], 1);
    let b = channel("b").await?;
    assert!(!b.enabled && b.pruned_at.is_some());

    let applied = client.apply(&only_a).await;
    assert_eq!(applied["changed"], false);
    assert_eq!(actions(&applied), [("b", "pruned_before"), ("c", "orphaned")]);

    let applied = client.settle(&all).await;
    assert_eq!(actions(&applied), [("b", "update")]);
    assert!(channel("b").await?.enabled && !channel("c").await?.enabled);
    assert_eq!(channel("b").await?.pruned_at, None);

    // Once anyone else says that it is off, it is theirs...
    client.apply(&only_a).await;
    let b = channel("b").await?;
    app.put(format!("/api/v1/notification-channels/{}", b.id))
        .token(&client.write)
        .json(json!({ "name": "b", "kind": "email", "to": "b@example.com", "enabled": false }))
        .await
        .assert_ok();
    assert_eq!(channel("b").await?.pruned_at, None);
    assert_eq!(client.apply(&all).await["changed"], false);

    let applied = client.apply(&pruning(channels(json!([mail("a")])), "delete")).await;
    assert_eq!(actions(&applied), [("b", "delete"), ("c", "delete")]);
    assert_eq!(NotificationChannel::query().count().await?, 1);

    Ok(())
}

async fn alerting(channel: &NotificationChannel) -> laravel::Result<()> {
    let mut chain = Chain::default();
    chain.add(
        "trigger",
        NodeKind::MonitorDown,
        Some(json!({ "scope": { "kind": "all", "ids": [] } })),
    );
    chain.add(
        "notify",
        NodeKind::Notify,
        Some(json!({ "targets": { "kind": "channels", "channel_ids": [channel.id] }, "message": null })),
    );
    flows::create(NewFlow {
        name: "Nights".into(),
        graph: chain.into_graph(),
        origin: FlowOrigin::Custom,
        template_key: None,
        created_by: None,
    })
    .await?;

    Ok(())
}

#[laravel::test]
async fn a_channel_that_an_automation_alerts_stays(app: Application) -> laravel::Result<()> {
    let client = Client::new(&app).await?;
    client.apply(&channels(json!([mail("a"), mail("b")]))).await;
    alerting(&channel("b").await?).await?;

    let applied = client.apply(&pruning(channels(json!([mail("a")])), "delete")).await;
    assert_eq!(actions(&applied), [("b", "keep")]);
    assert_eq!(
        applied["warnings"][0]["message"],
        "b was not deleted, as it is still used by the automation \"Nights\"."
    );

    Ok(())
}

#[laravel::test]
async fn a_channel_that_something_else_uses_stays(app: Application) -> laravel::Result<()> {
    let client = Client::new(&app).await?;
    client
        .apply(&channels(json!([
            mail("a"),
            mail("b"),
            mail("c"),
            mail("d"),
            mail("e")
        ])))
        .await;
    let theirs = ManagedBy {
        tool: "terraform".to_owned(),
        scope: None,
    };
    let outside = create!(Monitor::factory() { alert_all_channels: false, managed_by: theirs }).await?;
    outside.notification_channels().attach([channel("b").await?.id]).await?;
    create!(NotificationChannel::factory() { backup_channel_id: channel("c").await?.id }).await?;
    // Its own backup goes along with it, unless it stays itself...
    let (mut b, d) = (channel("b").await?, channel("d").await?);
    update!(b {
        backup_channel_id: Some(d.id)
    })
    .await?;

    for (prune, gone) in [("pause", "disable"), ("delete", "delete")] {
        let applied = client.preview(&pruning(channels(json!([mail("a")])), prune)).await;
        assert_eq!(
            actions(&applied),
            [("b", "keep"), ("c", "keep"), ("d", "keep"), ("e", gone)]
        );
        assert_eq!(applied["items"][0]["reason"], "still_used");
        assert_eq!(applied["summary"]["prune"], 1);
        let warnings = applied["warnings"].as_array().unwrap();
        assert_eq!(warnings.len(), 3);
        assert_eq!(
            warnings[2]["message"],
            format!(
                "d was not {}d, as it is still used by the notification channel \"b\".",
                gone
            )
        );
    }

    // A monitor outside that alerts every channel would lose any of them...
    update!(Monitor::query().filter(Monitor::id.eq(outside.id)) { alert_all_channels: true }).await?;
    let applied = client.apply(&pruning(channels(json!([mail("a")])), "pause")).await;
    assert_eq!(applied["changed"], false);
    assert_eq!(actions(&applied)[3], ("e", "keep"));

    // One of the document that does so wants whatever is left.
    let id = outside.id.to_string();
    let mut taken = ping("outside");
    taken["adopt_id"] = json!(id);
    let mut whole = pruning(channels(json!([mail("a")])), "pause");
    whole["monitors"] = json!([taken]);
    whole["options"]["adopt"] = json!("any");
    let applied = client.apply(&whole).await;
    let disabled = |(_, action): &&(&str, &str)| *action == "disable";
    assert_eq!(actions(&applied).iter().filter(disabled).count(), 3);
    assert!(channel("c").await?.enabled);

    Ok(())
}
