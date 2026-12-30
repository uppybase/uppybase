use app::jobs::{RecordMailNews, SendAlert};
use app::models::{
    AlertDelivery, ChannelConfig, DeliveryKind, DeliveryStatus, Incident, LogEntry, MailConfig, MailKind, MailMessage,
    MailProvider, MailSettings, MailStatus, MailWebhook, Monitor, NotificationChannel, User,
};
use app::support::mail_webhooks::{MailNews, Named};
use hmac::{Hmac, KeyInit, Mac};
use laravel::model::{create, update};
use laravel::queue;
use laravel::str::Uuid;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use serde_json::Value;
use sha2::Sha256;

const SECRET: &str = "whsec_ours";

fn hash(secret: &str, content: &str) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).unwrap();
    mac.update(content.as_bytes());

    hex::encode(mac.finalize().into_bytes())
}

async fn from_shipmail(app: &Application, secret: &str, seconds_ago: i64, event: &Value) -> TestResponse {
    let body = event.to_string();
    let stamp = laravel::now().timestamp().as_second() - seconds_ago;

    app.post("/webhooks/mail/shipmail")
        .header("x-shipmail-timestamp", stamp.to_string())
        .header("x-shipmail-signature", hash(secret, &format!("v1={stamp}\n{body}")))
        .body(body)
        .await
}

async fn from_mailersend(app: &Application, secret: &str, event: &Value) -> TestResponse {
    let body = event.to_string();

    app.post("/webhooks/mail/mailersend")
        .header("signature", hash(secret, &body))
        .body(body)
        .await
}

fn shipmail(event: &str, reference: Uuid) -> Value {
    json!({
        "event_id": "evt_1",
        "event_type": format!("message.{event}"),
        "created_at": laravel::now().timestamp().to_string(),
        "test": false,
        "data": {
            "tracked_message_id": "msg_1",
            "client_reference": reference,
            "recipients": [{ "email_address": "ops@example.com", "smtp_response": "550 No such user", "suppressed": false }],
        },
    })
}

fn mailersend(event: &str, id: &str) -> Value {
    json!({
        "type": format!("activity.{event}"),
        "created_at": laravel::now().timestamp().to_string(),
        "data": { "id": "act_1", "message_id": id, "meta": { "bounce_reason": "Mailbox full" } },
    })
}

async fn webhook(provider: MailProvider) -> laravel::Result<MailWebhook> {
    create!(MailWebhook {
        provider,
        secret: SECRET.to_owned()
    })
    .await
}

async fn message(provider: MailProvider, kind: MailKind, status: MailStatus) -> laravel::Result<MailMessage> {
    create!(MailMessage {
        kind,
        provider,
        provider_id: Some("msg_1".to_owned()),
        recipient: Some("ops@example.com".to_owned()),
        subject: "Website is down",
        status,
        attempts: 1,
        created_at: laravel::now(),
        last_attempt_at: laravel::now(),
    })
    .await
}

async fn status_of(message: &MailMessage) -> laravel::Result<MailStatus> {
    Ok(MailMessage::find_or_fail(message.id).await?.status)
}

#[laravel::test]
async fn each_provider_says_what_became_of_an_email(app: Application) -> laravel::Result<()> {
    let ours = webhook(MailProvider::Shipmail).await?;
    webhook(MailProvider::Mailersend).await?;

    let one = message(MailProvider::Shipmail, MailKind::PageNews, MailStatus::Sent).await?;
    from_shipmail(&app, SECRET, 0, &shipmail("delivered", one.id))
        .await
        .assert_ok();
    let one = MailMessage::find_or_fail(one.id).await?;
    assert_eq!(one.status, MailStatus::Delivered);
    assert!(one.delivered_at.is_some() && one.error.is_none());
    assert!(MailWebhook::find_or_fail(ours.id).await?.last_received_at.is_some());

    let two = message(MailProvider::Mailersend, MailKind::PageNews, MailStatus::Sent).await?;
    from_mailersend(&app, SECRET, &mailersend("hard_bounced", "msg_1"))
        .await
        .assert_ok();
    let two = MailMessage::find_or_fail(two.id).await?;
    assert_eq!(
        (two.status, two.error.as_deref()),
        (MailStatus::Bounced, Some("Mailbox full"))
    );
    assert!(two.failed_at.is_some());
    // The other provider's email has the same id by chance.
    assert_eq!(status_of(&one).await?, MailStatus::Delivered);

    let told = LogEntry::query()
        .filter(LogEntry::event.eq("mail.bounced"))
        .count()
        .await?;
    assert_eq!(told, 1);

    Ok(())
}

#[laravel::test]
async fn news_that_comes_late_or_twice_never_takes_an_email_back(app: Application) -> laravel::Result<()> {
    webhook(MailProvider::Shipmail).await?;
    let mail = message(MailProvider::Shipmail, MailKind::PageNews, MailStatus::Sending).await?;

    for (event, status) in [
        ("delivered", MailStatus::Delivered),
        ("sent", MailStatus::Delivered),
        ("delayed", MailStatus::Delivered),
        ("delivered", MailStatus::Delivered),
        ("complained", MailStatus::Complained),
        ("bounced", MailStatus::Complained),
    ] {
        from_shipmail(&app, SECRET, 0, &shipmail(event, mail.id))
            .await
            .assert_ok();
        assert_eq!(status_of(&mail).await?, status, "after {event}");
    }

    Ok(())
}

#[laravel::test]
async fn only_the_provider_itself_is_believed(app: Application) -> laravel::Result<()> {
    let mail = message(MailProvider::Shipmail, MailKind::PageNews, MailStatus::Sent).await?;
    let event = shipmail("bounced", mail.id);

    // Not connected, so the provider had better try again later.
    from_shipmail(&app, SECRET, 0, &event).await.assert_status(503);
    webhook(MailProvider::Shipmail).await?;
    webhook(MailProvider::Mailersend).await?;

    from_shipmail(&app, "whsec_other", 0, &event)
        .await
        .assert_unauthorized();
    from_shipmail(&app, SECRET, 301, &event).await.assert_unauthorized();
    app.post("/webhooks/mail/shipmail")
        .body(event.to_string())
        .await
        .assert_unauthorized();
    app.post("/webhooks/mail/resend").body("{}").await.assert_not_found();
    assert_eq!(status_of(&mail).await?, MailStatus::Sent);

    // For a day after a new secret, the old one signs in a header of its own.
    let (body, stamp) = (event.to_string(), laravel::now().timestamp().as_second());
    app.post("/webhooks/mail/shipmail")
        .header("x-shipmail-timestamp", stamp.to_string())
        .header(
            "x-shipmail-signature",
            hash("whsec_new", &format!("v1={stamp}\n{body}")),
        )
        .header(
            "x-shipmail-signature-previous",
            hash(SECRET, &format!("v1={stamp}\n{body}")),
        )
        .body(body)
        .await
        .assert_ok();
    assert_eq!(status_of(&mail).await?, MailStatus::Bounced);

    Ok(())
}

#[laravel::test]
async fn the_test_secret_everyone_knows_opens_nothing(app: Application) -> laravel::Result<()> {
    const PUBLIC: &str = "test_Am3L1GuOIc4blLUuHqAPxxwkZaJyEk8G";
    let mail = message(MailProvider::Mailersend, MailKind::PageNews, MailStatus::Sent).await?;

    // MailerSend tries the address before it gives out the real secret.
    from_mailersend(&app, PUBLIC, &json!({ "type": "webhook.test" }))
        .await
        .assert_ok();
    create!(MailWebhook {
        provider: MailProvider::Mailersend,
        secret: PUBLIC.to_owned()
    })
    .await?;
    from_mailersend(&app, PUBLIC, &mailersend("hard_bounced", "msg_1"))
        .await
        .assert_unauthorized();

    assert_eq!(status_of(&mail).await?, MailStatus::Sent);

    Ok(())
}

#[laravel::test]
async fn an_email_that_was_only_pretend_counts_for_a_test_key_alone(app: Application) -> laravel::Result<()> {
    webhook(MailProvider::Shipmail).await?;
    let mail = message(MailProvider::Shipmail, MailKind::PageNews, MailStatus::Sent).await?;
    let mut event = shipmail("bounced", mail.id);
    event["test"] = json!(true);

    from_shipmail(&app, SECRET, 0, &event).await.assert_ok();
    assert_eq!(status_of(&mail).await?, MailStatus::Sent);

    MailSettings::factory()
        .sending_through(MailConfig::Shipmail {
            key: "sm_test_1".into(),
        })
        .create()
        .await?;
    from_shipmail(&app, SECRET, 0, &event).await.assert_ok();
    assert_eq!(status_of(&mail).await?, MailStatus::Bounced);

    Ok(())
}

#[laravel::test]
async fn news_ahead_of_the_providers_own_answer_waits_for_it(app: Application) -> laravel::Result<()> {
    let news = |message| MailNews {
        provider: MailProvider::Mailersend,
        message,
        status: MailStatus::Delivered,
        reason: None,
        happened_at: None,
        is_test: false,
    };
    let unknown = || RecordMailNews {
        news: news(Named::Theirs("msg_1".into())),
    };

    app.job(unknown()).attempt(1).await.assert_released_after(5.seconds());
    app.job(unknown()).attempt(4).await.assert_succeeded();
    app.job(RecordMailNews {
        news: news(Named::Ours(Uuid::new_v4())),
    })
    .await
    .assert_succeeded();

    Ok(())
}

#[laravel::test]
async fn an_alert_that_bounced_goes_to_the_backup_once(app: Application) -> laravel::Result<()> {
    for (resolved, backups) in [(false, 1), (true, 0)] {
        let queue = queue::fake().only::<SendAlert>();
        MailWebhook::query().delete().await?;
        webhook(MailProvider::Shipmail).await?;
        let backup = NotificationChannel::factory().create().await?;
        let mut channel = NotificationChannel::factory()
            .sending_to(ChannelConfig::Email {
                to: "ops@example.com".into(),
            })
            .create()
            .await?;
        update!(channel {
            backup_channel_id: Some(backup.id)
        })
        .await?;
        let monitor = Monitor::factory().create().await?;
        let incident = create!(Incident {
            monitor: &monitor,
            cause: "Unexpected status 503",
            started_at: laravel::now().timestamp(),
            resolved_at: resolved.then(|| laravel::now().timestamp()),
        })
        .await?;
        let delivery = create!(AlertDelivery {
            notification_channel_id: Some(channel.id),
            channel_name: channel.name.clone(),
            channel_kind: channel.kind,
            incident_id: incident.id,
            event: "monitor.down",
            kind: DeliveryKind::Alert,
            status: DeliveryStatus::Sent,
            created_at: laravel::now(),
        })
        .await?;
        let mut mail = message(MailProvider::Shipmail, MailKind::Alert, MailStatus::Sent).await?;
        update!(mail {
            alert_delivery_id: Some(delivery.id)
        })
        .await?;

        for _ in 0..2 {
            from_shipmail(&app, SECRET, 0, &shipmail("bounced", mail.id))
                .await
                .assert_ok();
        }

        let delivery = AlertDelivery::find_or_fail(delivery.id).await?;
        assert_eq!(delivery.status, DeliveryStatus::Failed);
        assert_eq!(delivery.error.as_deref(), Some("The email bounced: 550 No such user"));
        queue.assert_pushed_times::<SendAlert>(backups);
        if backups > 0 {
            queue.assert_pushed_where::<SendAlert>(|job| {
                job.channel_id == backup.id
                    && job.alert.title == "Website is down"
                    && job.alert.body.starts_with("Unexpected status 503")
                    && job.alert.incident_id == Some(incident.id)
            });
        }
    }

    Ok(())
}

#[laravel::test]
async fn an_admin_connects_a_provider_and_the_secret_stays_on_the_server(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let viewer = User::factory().viewer().create().await?;
    let set = async |user: &User, provider: &str, secret: &str| {
        app.put(format!("/settings/mail/webhooks/{provider}"))
            .acting_as(user)
            .json(json!({ "signing_secret": secret }))
            .await
    };

    set(&viewer, "shipmail", "whsec_first").await.assert_forbidden();
    set(&admin, "resend", "whsec_first").await.assert_not_found();
    set(&admin, "mailersend", "test_Am3L1GuOIc4blLUuHqAPxxwkZaJyEk8G")
        .await
        .assert_unprocessable();
    set(&admin, "shipmail", "whsec_first")
        .await
        .assert_redirect_to("/settings/mail");
    set(&admin, "shipmail", "whsec_second")
        .await
        .assert_redirect_to("/settings/mail");

    let stored = MailWebhook::of(MailProvider::Shipmail).await?.unwrap();
    assert_eq!(&*stored.secret, "whsec_second");
    let page = app.get("/settings/mail").acting_as(&admin).await;
    page.assert_dont_see("whsec_second");
    page.assert_inertia()
        .equals("webhooks.0.provider", "shipmail")
        .equals("webhooks.0.is_connected", true)
        .equals("webhooks.1.is_connected", false);

    app.delete("/settings/mail/webhooks/shipmail")
        .acting_as(&admin)
        .await
        .assert_redirect_to("/settings/mail");
    assert!(MailWebhook::of(MailProvider::Shipmail).await?.is_none());

    Ok(())
}
