use app::actions::alerts::Alert;
use app::jobs::{RetryAlertMail, SendAlert};
use app::models::{
    AlertDelivery, ChannelConfig, DeliveryKind, DeliveryStatus, Incident, MailConfig, MailMessage, MailSettings,
    MailStatus, Monitor, NotificationChannel, User,
};
use laravel::http::client;
use laravel::model::{create, update};
use laravel::queue;
use laravel::testing::prelude::*;

struct Scene {
    mail: NotificationChannel,
    incident: Incident,
    delivery: AlertDelivery,
    alert: Alert,
}

impl Scene {
    fn job(&self) -> SendAlert {
        SendAlert {
            channel_id: self.mail.id,
            alert: self.alert.clone(),
            delivery_id: Some(self.delivery.id),
        }
    }

    fn retry(&self) -> RetryAlertMail {
        RetryAlertMail {
            channel_id: self.mail.id,
            alert: self.alert.clone(),
            delivery_id: self.delivery.id,
        }
    }

    async fn delivery(&self) -> laravel::Result<AlertDelivery> {
        AlertDelivery::find_or_fail(self.delivery.id).await
    }

    async fn message(&self) -> laravel::Result<MailMessage> {
        MailMessage::find_or_fail(self.delivery.id).await
    }

    async fn backups(&self) -> laravel::Result<u64> {
        AlertDelivery::query()
            .filter(AlertDelivery::backup_for_id.eq(self.delivery.id))
            .count()
            .await
    }
}

/// An outage whose alert goes out by email, through Shipmail.
async fn outage(with_backup: bool) -> laravel::Result<Scene> {
    MailSettings::factory()
        .sending_through(MailConfig::Shipmail {
            key: "sm_live_1".into(),
        })
        .create()
        .await?;
    let mut mail = NotificationChannel::factory()
        .sending_to(ChannelConfig::Email {
            to: "ops@example.com".into(),
        })
        .create()
        .await?;
    if with_backup {
        let backup = NotificationChannel::factory().create().await?;
        update!(mail {
            backup_channel_id: Some(backup.id)
        })
        .await?;
    }
    let monitor = create!(Monitor::factory() { name: "Website" }).await?;
    let incident = create!(Incident {
        monitor: &monitor,
        cause: "Unexpected status 503",
        started_at: laravel::now().timestamp(),
    })
    .await?;
    let delivery = create!(AlertDelivery {
        notification_channel_id: Some(mail.id),
        channel_name: mail.name.clone(),
        channel_kind: mail.kind,
        incident_id: incident.id,
        event: "monitor.down",
        kind: DeliveryKind::Alert,
        status: DeliveryStatus::Queued,
        created_at: laravel::now(),
    })
    .await?;
    let alert = Alert::for_incident(&monitor, &incident)?;

    Ok(Scene {
        mail,
        incident,
        delivery,
        alert,
    })
}

fn taken() -> client::FakeResponse {
    client::response()
        .status(201)
        .json(json!({ "id": "msg_1", "status": "queued" }))
}

#[laravel::test]
async fn a_provider_that_is_down_gets_the_backup_told_while_the_email_keeps_trying(
    app: Application,
) -> laravel::Result<()> {
    let queue = queue::fake().only::<SendAlert>().only::<RetryAlertMail>();
    let scene = outage(true).await?;
    let _http = client::fake().with("*", client::response().status(503));

    app.job(scene.job()).attempt(1).await.assert_failed();
    app.job(scene.job()).attempt(2).await.assert_failed();
    assert_eq!(scene.backups().await?, 0);
    queue.assert_not_pushed::<RetryAlertMail>();

    app.job(scene.job()).attempt(3).await.assert_failed();
    assert_eq!(scene.backups().await?, 1);
    assert_eq!(scene.delivery().await?.status, DeliveryStatus::Failed);
    assert_eq!(scene.message().await?.status, MailStatus::Retrying);
    queue.assert_pushed_times::<RetryAlertMail>(1);
    queue.assert_pushed_times::<SendAlert>(1);

    // Still down, and then back: the alert arrives after all, and the backup is not told twice.
    app.job(scene.retry()).attempt(1).await.assert_failed();
    let http = client::fake().with("*", taken());
    app.job(scene.retry()).attempt(2).await.assert_succeeded();
    http.assert_sent(|request| request.data()["client_reference"] == json!(scene.delivery.id));
    assert_eq!(scene.delivery().await?.status, DeliveryStatus::Sent);
    let message = scene.message().await?;
    assert_eq!((message.status, message.attempts), (MailStatus::Sent, 5));
    assert_eq!(scene.backups().await?, 1);

    Ok(())
}

#[laravel::test]
async fn an_email_refused_for_good_goes_to_the_backup_at_once(app: Application) -> laravel::Result<()> {
    let answers = [
        client::response().status(401),
        client::response()
            .status(422)
            .json(json!({ "error": { "code": "recipient_suppressed" } })),
        // Nobody knows whether it left, so it is not sent again, but the backup is told.
        client::response()
            .status(409)
            .json(json!({ "error": { "type": "reconciliation_required" } })),
        client::response().status(202).json(json!({ "object": "held_message" })),
    ];

    for answer in answers {
        let queue = queue::fake().only::<SendAlert>().only::<RetryAlertMail>();
        MailSettings::query().delete().await?;
        let scene = outage(true).await?;
        let _http = client::fake().with("*", answer);

        app.job(scene.job()).attempt(1).await.assert_failed();

        assert_eq!(scene.backups().await?, 1);
        assert_eq!(scene.delivery().await?.status, DeliveryStatus::Failed);
        assert!(scene.message().await?.failed_at.is_some());
        queue.assert_not_pushed::<RetryAlertMail>();
    }

    Ok(())
}

#[laravel::test]
async fn a_provider_over_its_limit_gets_the_time_it_asks_for(app: Application) -> laravel::Result<()> {
    let queue = queue::fake().only::<SendAlert>().only::<RetryAlertMail>();
    let scene = outage(true).await?;
    let busy = |seconds: i64| {
        client::response()
            .status(429)
            .json(json!({ "error": { "message": "Slow down", "retry_after": seconds } }))
    };

    let _http = client::fake().with("*", busy(45));
    app.job(scene.job())
        .attempt(1)
        .await
        .assert_released_after(45.seconds());
    assert_eq!(scene.backups().await?, 0);

    // Longer than an outage alert should wait, so the backup does not.
    let _http = client::fake().with("*", busy(900));
    app.job(scene.job()).attempt(2).await.assert_failed();
    assert_eq!(scene.backups().await?, 1);
    queue.assert_pushed_times::<RetryAlertMail>(1);
    app.job(scene.retry()).await.assert_released_after(900.seconds());

    // A daily limit outlasts the hour.
    let _http = client::fake().with("*", busy(30_000));
    app.job(scene.retry()).await.assert_failed();

    Ok(())
}

#[laravel::test]
async fn an_outage_that_is_over_is_only_mailed_when_nobody_heard_of_it(app: Application) -> laravel::Result<()> {
    for with_backup in [true, false] {
        let _queue = queue::fake().only::<SendAlert>().only::<RetryAlertMail>();
        MailSettings::query().delete().await?;
        let mut scene = outage(with_backup).await?;
        let _http = client::fake().with("*", client::response().status(503));
        app.job(scene.job()).attempt(3).await.assert_failed();
        update!(scene.incident { resolved_at: Some(laravel::now().timestamp()) }).await?;

        let http = client::fake().with("*", taken());
        app.job(scene.retry()).await.assert_succeeded();

        if with_backup {
            http.assert_nothing_sent();
            assert_eq!(scene.message().await?.status, MailStatus::Failed);
        } else {
            http.assert_sent(|request| {
                request.data()["subject"] == "Website is down (over by now)"
                    && request.data()["text"]
                        .as_str()
                        .is_some_and(|text| text.contains("This is over"))
            });
            assert_eq!(scene.delivery().await?.status, DeliveryStatus::Sent);
        }
    }

    Ok(())
}

#[laravel::test]
async fn a_channel_turned_off_meanwhile_gets_no_late_email(app: Application) -> laravel::Result<()> {
    let _queue = queue::fake().only::<SendAlert>().only::<RetryAlertMail>();
    let mut scene = outage(false).await?;
    let _http = client::fake().with("*", client::response().status(503));
    app.job(scene.job()).attempt(3).await.assert_failed();
    update!(scene.mail { enabled: false }).await?;

    let http = client::fake();
    app.job(scene.retry()).await.assert_succeeded();

    http.assert_nothing_sent();
    assert_eq!(scene.message().await?.status, MailStatus::Failed);

    Ok(())
}

#[laravel::test]
async fn an_email_channel_without_a_way_around_mail_is_pointed_out_to_admins(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let viewer = User::factory().viewer().create().await?;
    let mut scene = outage(false).await?;
    let dashboard = async |user: &User, count: usize| {
        app.get("/")
            .acting_as(user)
            .await
            .assert_inertia()
            .has_count("channelsWithoutBackup", count);
    };

    dashboard(&admin, 1).await;
    dashboard(&viewer, 0).await;

    // Another email channel fails along with it.
    let second = NotificationChannel::factory()
        .sending_to(ChannelConfig::Email {
            to: "second@example.com".into(),
        })
        .create()
        .await?;
    update!(scene.mail { backup_channel_id: Some(second.id) }).await?;
    dashboard(&admin, 2).await;

    let slack = NotificationChannel::factory().create().await?;
    update!(scene.mail { backup_channel_id: Some(slack.id) }).await?;
    app.get("/")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .has_count("channelsWithoutBackup", 1)
        .equals("channelsWithoutBackup.0.id", second.id);

    Ok(())
}
