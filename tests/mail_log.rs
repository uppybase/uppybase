use app::actions::alerts::Alert;
use app::actions::{deliveries, mail_log, retention};
use app::jobs::SendPageMail;
use app::mail::{PageNews, Sender};
use app::models::{
    AlertDelivery, ChannelConfig, DeliveryKind, DeliveryStatus, LogEntry, MailConfig, MailKind, MailMessage,
    MailProvider, MailSettings, MailStatus, MailgunRegion, NotificationChannel, PageMailDelivery, PageMailKind,
    PageSubscriber, StatusPage, User,
};
use app::support::mail_providers::ShipmailTransport;
use app::support::mail_verdict::Verdict;
use laravel::http::client;
use laravel::mail::{self, Email, Mailable, Transport};
use laravel::model::{create, update};
use laravel::queue;
use laravel::str::{Uuid, uuid7};
use laravel::testing::prelude::*;
use serde_json::Value;

const KEY: &str = "sm_live_key";

async fn sending_through(config: MailConfig) -> laravel::Result<()> {
    MailSettings::query().delete().await?;
    MailSettings::factory().sending_through(config).create().await?;

    Ok(())
}

async fn email_channel() -> laravel::Result<(NotificationChannel, AlertDelivery)> {
    let config = ChannelConfig::Email {
        to: "ops@example.com".into(),
    };
    let channel = create!(NotificationChannel::factory() {
        name: "Mail",
        kind: app::models::ChannelKind::Email,
        config,
    })
    .await?;
    let delivery = create!(AlertDelivery {
        notification_channel_id: Some(channel.id),
        channel_name: channel.name.clone(),
        channel_kind: channel.kind,
        event: "monitor.down",
        kind: DeliveryKind::Alert,
        status: DeliveryStatus::Queued,
        created_at: laravel::now(),
    })
    .await?;

    Ok((channel, delivery))
}

fn news(delivery_id: Uuid) -> laravel::Result<Email> {
    mail::render(
        PageNews {
            sender: Sender {
                from: Some(("news@acme.test", "Acme").into()),
                reply_to: Some("answers@acme.test".into()),
            },
            delivery_id,
            kind: PageMailKind::Outage,
            page: "Acme".into(),
            page_url: "https://status.acme.test".into(),
            subject: "Checkout is down".into(),
            body: None,
            unsubscribe_url: "https://status.acme.test/subscription/abc/cancellation".into(),
        }
        .build()?
        .to("ann@example.com"),
    )
}

#[laravel::test]
async fn an_email_leaves_one_row_that_never_holds_what_it_said(app: Application) -> laravel::Result<()> {
    create!(User::factory() { email: "ada@example.com" }).await?;
    MailSettings::factory().create().await?;
    let _http = client::fake().with("api.postmarkapp.com/*", json!({ "MessageID": "pm-1" }));

    app.post("/forgot-password")
        .form([("email", "ada@example.com")])
        .await
        .assert_redirect();

    let message = MailMessage::query().first_or_fail().await?;
    assert_eq!(message.kind, MailKind::PasswordReset);
    assert_eq!(message.provider, MailProvider::Postmark);
    assert_eq!(message.provider_id.as_deref(), Some("pm-1"));
    assert_eq!(message.recipient.as_deref(), Some("ada@example.com"));
    assert_eq!(message.subject, "Reset your uppybase password");
    assert_eq!((message.status, message.attempts), (MailStatus::Sent, 1));
    assert!(message.sent_at.is_some());
    assert!(!serde_json::to_string(&message)?.contains("/reset-password"));
    app.assert_database_count("mail_messages", 1).await;

    Ok(())
}

#[laravel::test]
async fn attempts_at_one_alert_share_a_row_and_a_reference(_app: Application) -> laravel::Result<()> {
    sending_through(MailConfig::Shipmail { key: KEY.into() }).await?;
    let (channel, delivery) = email_channel().await?;
    let http = client::fake().with(
        "shipmail.to/*",
        client::sequence().push(client::response().status(503)).push(
            client::response()
                .status(201)
                .json(json!({ "id": "msg_1", "status": "queued" })),
        ),
    );

    let alert = Alert::test();
    assert!(deliveries::deliver(&channel, &alert, Some(delivery.id)).await.is_err());
    let message = MailMessage::find_or_fail(delivery.id).await?;
    assert_eq!((message.status, message.attempts), (MailStatus::Retrying, 1));
    assert!(message.failed_at.is_none());

    deliveries::deliver(&channel, &alert, Some(delivery.id)).await?;
    let message = MailMessage::find_or_fail(delivery.id).await?;
    assert_eq!((message.status, message.attempts), (MailStatus::Sent, 2));
    assert_eq!(message.kind, MailKind::Alert);
    assert_eq!(message.alert_delivery_id, Some(delivery.id));
    assert_eq!(message.provider_id.as_deref(), Some("msg_1"));
    assert!(message.error.is_none());

    let references: Vec<_> = http
        .sent()
        .iter()
        .map(|request| request.data()["client_reference"].clone())
        .collect();
    assert_eq!(references, [json!(delivery.id), json!(delivery.id)]);

    Ok(())
}

#[laravel::test]
async fn an_email_leaves_when_the_log_cannot_be_written(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    MailSettings::factory().create().await?;
    let http = client::fake().with("*", json!({ "MessageID": "pm-1" }));
    laravel::db::query!("ALTER TABLE mail_messages RENAME TO mail_messages_away")
        .update()
        .await?;

    app.post("/settings/mail/test")
        .acting_as(&admin)
        .from("/settings/mail")
        .follow_redirects()
        .await
        .assert_inertia()
        .flash("toast.key", "mail_test_sent");
    http.assert_sent_count(1);

    Ok(())
}

#[laravel::test]
async fn a_refused_test_is_over_at_once_and_noted_in_the_log(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    MailSettings::factory().create().await?;
    let _http = client::fake().with("*", client::response().status(503));

    for _ in 0..2 {
        app.post("/settings/mail/test")
            .acting_as(&admin)
            .await
            .assert_redirect();
    }

    let messages = MailMessage::query().get().await?;
    assert_eq!(messages.len(), 2);
    assert!(
        messages
            .iter()
            .all(|message| message.status == MailStatus::Failed && message.failed_at.is_some())
    );
    // Once an hour is enough; the mail log has them all.
    let told = LogEntry::query()
        .filter(LogEntry::event.eq("mail.failed"))
        .get()
        .await?;
    assert_eq!(told.len(), 1);
    assert_eq!(told[0].context["mail"], "test");
    assert!(!told[0].context.to_string().contains('@'));

    Ok(())
}

#[laravel::test]
async fn a_subscriber_who_leaves_leaves_no_address_behind(app: Application) -> laravel::Result<()> {
    let queue = queue::fake().only::<SendPageMail>();
    let admin = User::factory().create().await?;
    MailSettings::factory().create().await?;
    let page = create!(StatusPage::factory() { slug: "acme", subscriptions_enabled: true }).await?;
    let ann = create!(PageSubscriber::factory() { status_page_id: page.id, email: "ann@example.com" }).await?;
    create!(PageSubscriber::factory() { status_page_id: page.id, email: "bob@example.com" }).await?;
    app.post(format!("/status-pages/{}/announcements", page.id))
        .acting_as(&admin)
        .json(json!({ "title": "News", "notify_subscribers": true }))
        .await
        .assert_redirect();
    queue.assert_pushed_times::<SendPageMail>(2);
    let _http = client::fake().with("*", json!({ "MessageID": "pm-1" }));
    for delivery in PageMailDelivery::query().get().await? {
        app.job(SendPageMail {
            delivery_id: delivery.id,
        })
        .await
        .assert_succeeded();
        let message = MailMessage::find_or_fail(delivery.id).await?;
        assert_eq!(message.kind, MailKind::PageNews);
        assert_eq!(message.page_mail_delivery_id, Some(delivery.id));
    }

    app.post(format!("/status/acme/subscription/{}/cancellation", ann.token))
        .await
        .assert_ok();

    let mut recipients: Vec<_> = MailMessage::query()
        .get()
        .await?
        .into_iter()
        .map(|message| message.recipient)
        .collect();
    recipients.sort();
    assert_eq!(recipients, [None, Some("bob@example.com".to_owned())]);

    Ok(())
}

#[laravel::test]
async fn what_was_lost_is_closed_and_old_mail_goes(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    sending_through(MailConfig::Shipmail { key: KEY.into() }).await?;
    let (channel, delivery) = email_channel().await?;
    let _http = client::fake().with("*", client::response().status(503));
    let _ = deliveries::deliver(&channel, &Alert::test(), Some(delivery.id)).await;

    app.travel(1.hours());
    mail_log::close_lost().await?;
    assert_eq!(
        MailMessage::find_or_fail(delivery.id).await?.status,
        MailStatus::Retrying
    );

    app.travel(2.hours());
    mail_log::close_lost().await?;
    assert_eq!(MailMessage::find_or_fail(delivery.id).await?.status, MailStatus::Failed);

    app.travel(28.days());
    retention::prune().await?;
    app.assert_database_count("mail_messages", 1).await;
    app.travel(3.days());
    retention::prune().await?;
    app.assert_database_count("mail_messages", 0).await;

    Ok(())
}

#[laravel::test]
async fn an_attempt_never_undoes_what_a_webhook_said(_app: Application) -> laravel::Result<()> {
    sending_through(MailConfig::Shipmail { key: KEY.into() }).await?;
    let (channel, delivery) = email_channel().await?;
    let _http = client::fake().with("*", client::response().status(503));
    let _ = deliveries::deliver(&channel, &Alert::test(), Some(delivery.id)).await;
    let mut message = MailMessage::find_or_fail(delivery.id).await?;
    update!(message {
        status: MailStatus::Delivered
    })
    .await?;

    let _ = deliveries::deliver(&channel, &Alert::test(), Some(delivery.id)).await;

    let message = MailMessage::find_or_fail(delivery.id).await?;
    assert_eq!((message.status, message.attempts), (MailStatus::Delivered, 2));

    Ok(())
}

#[laravel::test]
async fn no_provider_is_told_what_uppybase_keeps_about_an_email(app: Application) -> laravel::Result<()> {
    let configs = [
        MailConfig::Resend { key: "key".into() },
        MailConfig::Postmark { token: "key".into() },
        MailConfig::MailerSend { key: "key".into() },
        MailConfig::Mailgun {
            key: "key".into(),
            domain: "mg.example.com".into(),
            region: MailgunRegion::Eu,
        },
        MailConfig::Shipmail { key: "key".into() },
    ];
    let admin = User::factory().create().await?;

    for config in configs {
        sending_through(config).await?;
        let http = client::fake().with(
            "*",
            client::response()
                .header("X-Message-Id", "1")
                .json(json!({ "id": "1" })),
        );
        app.post("/settings/mail/test")
            .acting_as(&admin)
            .await
            .assert_redirect();

        let sent = http.sent();
        assert_eq!(sent.len(), 1);
        let body = String::from_utf8_lossy(sent[0].body()).to_lowercase();
        assert!(!body.contains("purpose") && !body.contains("\"kind\""), "{body}");
    }
    // The same holds for SMTP, whose message is built from the email's own fields.
    let mime = String::from_utf8(news(uuid7())?.to_mime().await?)?;
    assert!(!mime.to_lowercase().contains("purpose") && !mime.contains("page_news"));

    Ok(())
}

#[laravel::test]
async fn shipmail_receives_the_email(_app: Application) -> laravel::Result<()> {
    let http = client::fake().with(
        "*",
        client::response()
            .status(201)
            .json(json!({ "id": "msg_42", "status": "queued" })),
    );
    let delivery_id = uuid7();

    let sent = ShipmailTransport { key: KEY.into() }.send(&news(delivery_id)?).await?;

    assert_eq!(sent.id(), Some("msg_42"));
    http.assert_sent(|request| {
        let data = request.data();

        request.url() == "https://shipmail.to/api/v1/messages"
            && request.has_header("Authorization", "Bearer sm_live_key")
            && data["from"] == "news@acme.test"
            && data["to"] == json!([{ "address": "ann@example.com" }])
            && data["reply_to"] == json!({ "address": "answers@acme.test" })
            && data["subject"] == "Checkout is down"
            && data["client_reference"] == json!(delivery_id)
            && data["headers"][0]["name"] == "List-Unsubscribe"
            && data["headers"][1]["name"] == "List-Unsubscribe-Post"
            && data["html"].is_string()
            && data["text"].is_string()
    });

    Ok(())
}

#[laravel::test]
async fn each_answer_of_shipmail_says_whether_to_try_again(_app: Application) -> laravel::Result<()> {
    let error = |status: u16, error: Value| client::response().status(status).json(json!({ "error": error }));
    let temporary = |wait_seconds| Verdict::Temporary { wait_seconds };
    let cases = [
        (error(503, json!({ "message": "Busy" })), temporary(None)),
        (
            error(429, json!({ "message": "Slow down", "retry_after": 90 })),
            temporary(Some(90)),
        ),
        (error(429, json!({})).header("Retry-After", "30"), temporary(Some(30))),
        (
            error(409, json!({ "type": "conflict", "retry_after": 2 })),
            temporary(Some(2)),
        ),
        (error(409, json!({ "type": "conflict" })), Verdict::Final),
        (
            error(409, json!({ "type": "reconciliation_required" })),
            Verdict::Unknown,
        ),
        (error(401, json!({ "message": "Unknown key" })), Verdict::Final),
        (
            error(422, json!({ "details": [{ "code": "recipient_suppressed" }] })),
            Verdict::Suppressed,
        ),
        (
            client::response()
                .status(202)
                .json(json!({ "object": "held_message", "draft_id": "d1" })),
            Verdict::Final,
        ),
        // A reference it knows gets the email of that time, however that ended.
        (
            client::response()
                .status(201)
                .json(json!({ "id": "m", "status": "failed" })),
            Verdict::Final,
        ),
        (
            client::response()
                .status(201)
                .json(json!({ "id": "m", "status": "suppressed" })),
            Verdict::Suppressed,
        ),
    ];

    for (response, expected) in cases {
        let _http = client::fake().with("*", response);
        let error = ShipmailTransport { key: KEY.into() }
            .send(&news(uuid7())?)
            .await
            .unwrap_err();
        assert_eq!(Verdict::of(&error), expected, "{error}");
    }

    Ok(())
}

#[laravel::test]
async fn mailersend_taking_an_email_without_naming_it_sent_nothing(_app: Application) -> laravel::Result<()> {
    sending_through(MailConfig::MailerSend { key: "mlsn.1".into() }).await?;
    let (channel, delivery) = email_channel().await?;
    let _http = client::fake().with("*", client::response().status(202));

    let error = deliveries::deliver(&channel, &Alert::test(), Some(delivery.id))
        .await
        .unwrap_err();

    assert_eq!(Verdict::of(&error), Verdict::Suppressed);
    assert_eq!(
        MailMessage::find_or_fail(delivery.id).await?.status,
        MailStatus::Suppressed
    );

    Ok(())
}

#[laravel::test]
async fn answers_go_to_the_address_in_the_settings(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    app.put("/settings/mail")
        .acting_as(&admin)
        .json(json!({
            "provider": "shipmail",
            "api_key": "sm_test_1",
            "from_address": "hello@example.com",
            "from_name": "Acme",
            "reply_to": "Answers@Example.com",
        }))
        .await
        .assert_redirect_to("/settings/mail");
    app.get("/settings/mail")
        .acting_as(&admin)
        .await
        .assert_dont_see("sm_test_1")
        .assert_inertia()
        .equals("settings.reply_to", "answers@example.com")
        .equals("settings.is_test_key", true);
    let http = client::fake().with("*", client::response().status(201).json(json!({ "id": "m1" })));

    app.post("/settings/mail/test")
        .acting_as(&admin)
        .await
        .assert_redirect();
    http.assert_sent(|request| request.data()["reply_to"] == json!({ "address": "answers@example.com" }));

    // Only .env sends mail to the log.
    app.put("/settings/mail")
        .acting_as(&admin)
        .json(json!({ "provider": "log", "from_address": "a@example.com", "from_name": "A" }))
        .await
        .assert_invalid(&["provider"]);

    Ok(())
}

#[laravel::test]
async fn admins_find_an_email_by_its_address_its_status_and_its_kind(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let viewer = User::factory().viewer().create().await?;
    for (recipient, status, kind) in [
        ("ops@example.com", MailStatus::Bounced, MailKind::Alert),
        ("ann@example.com", MailStatus::Sent, MailKind::PageNews),
    ] {
        create!(MailMessage {
            kind,
            provider: MailProvider::Shipmail,
            recipient: Some(recipient.to_owned()),
            subject: "Website is down",
            status,
            attempts: 1,
            created_at: laravel::now(),
            last_attempt_at: laravel::now(),
        })
        .await?;
    }

    app.get("/settings/mail-log")
        .acting_as(&viewer)
        .await
        .assert_forbidden();
    for (query, count) in [
        ("", 2),
        ("?search=OPS", 1),
        ("?status=sent", 1),
        ("?kind=alert", 1),
        ("?kind=alert&status=sent", 0),
    ] {
        app.get(format!("/settings/mail-log{query}"))
            .acting_as(&admin)
            .await
            .assert_inertia()
            .component("settings/MailLog")
            .has_count("messages.data", count);
    }

    Ok(())
}
