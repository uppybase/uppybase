use app::actions::alerts::Alert;
use app::actions::connections::Connection;
use app::actions::monitors;
use app::actions::probes::Outcome;
use app::automations::events::{self as flow_events, EventType};
use app::events::{CertificateExpiring, CertificateRenewed, MonitorStatusChanged};
use app::jobs::{CheckMonitor, MatchFlows, SendAlert};
use app::mail::AlertMail;
use app::models::{
    AlertDelivery, ChannelConfig, DeliveryKind, DeliveryStatus, Incident, Monitor, MonitorStatus, NotificationChannel,
    User,
};
use laravel::http::client::{self, Request};
use laravel::model::{create, update};
use laravel::testing::prelude::*;
use laravel::{event, mail, queue};

/// Puts an event through the automations, the way recording a check does once its change is saved.
async fn announce(
    app: &Application,
    event: EventType,
    monitor: &Monitor,
    incident: Option<&Incident>,
) -> laravel::Result<()> {
    let event = flow_events::store(event, monitor, incident).await?;

    app.job(MatchFlows { event_id: event.id }).await.assert_succeeded();

    Ok(())
}

async fn check(app: &Application, monitor: &Monitor) -> laravel::Result<Monitor> {
    app.job(CheckMonitor { monitor_id: monitor.id })
        .await
        .assert_succeeded();

    Monitor::find_or_fail(monitor.id).await
}

#[laravel::test]
async fn going_down_opens_an_incident_and_recovering_closes_it(app: Application) -> laravel::Result<()> {
    let events = event::fake();
    let monitor = create!(Monitor::factory() { status: MonitorStatus::Up }).await?;

    {
        let _http = client::fake().with("example.com/health", 503);
        check(&app, &monitor).await?;
        check(&app, &monitor).await?;
    }

    let incident = monitor.incidents().first_or_fail().await?;
    assert!(incident.resolved_at.is_none());
    assert!(incident.cause.as_deref().is_some_and(|cause| cause.contains("503")));
    app.assert_database_count("incidents", 1).await;
    events.assert_dispatched_times::<MonitorStatusChanged>(1);

    let _http = client::fake().with("example.com/health", "OK");
    app.travel(5.minutes());
    check(&app, &monitor).await?;

    assert!(Incident::find_or_fail(incident.id).await?.resolved_at.is_some());
    events.assert_dispatched_times::<MonitorStatusChanged>(2);
    events.assert_dispatched_where::<MonitorStatusChanged>(|event| {
        event.status == MonitorStatus::Up && event.incident_id == incident.id
    });

    Ok(())
}

#[laravel::test]
async fn a_first_successful_check_alerts_nobody(app: Application) -> laravel::Result<()> {
    let events = event::fake();
    let _http = client::fake().with("example.com/health", "OK");
    let monitor = Monitor::factory().create().await?;

    assert_eq!(check(&app, &monitor).await?.status, MonitorStatus::Up);
    events.assert_not_dispatched::<MonitorStatusChanged>();

    Ok(())
}

#[laravel::test]
async fn a_status_change_queues_an_alert_per_enabled_channel(app: Application) -> laravel::Result<()> {
    let queue = queue::fake().only::<SendAlert>();
    let monitor = create!(Monitor::factory() { name: "API", status: MonitorStatus::Down }).await?;
    let incident = create!(Incident {
        monitor: &monitor,
        cause: "Unexpected status 503",
        started_at: laravel::now(),
    })
    .await?;
    let enabled = NotificationChannel::factory().create().await?;
    let disabled = NotificationChannel::factory().disabled().create().await?;

    announce(&app, EventType::MonitorDown, &monitor, Some(&incident)).await?;

    queue.assert_pushed_times::<SendAlert>(1);
    queue.assert_pushed_where::<SendAlert>(|job| {
        job.channel_id == enabled.id
            && job.alert.event == "monitor.down"
            && job.alert.title == "API is down"
            && job.alert.body == "Unexpected status 503"
            && job
                .alert
                .url
                .as_deref()
                .is_some_and(|url| url.ends_with(&format!("/monitors/{}", monitor.id)))
    });
    queue.assert_not_pushed_where::<SendAlert>(|job| job.channel_id == disabled.id);

    Ok(())
}

async fn announce_outage(app: &Application, monitor: &Monitor) -> laravel::Result<()> {
    let incident = create!(Incident {
        monitor,
        started_at: laravel::now(),
    })
    .await?;

    announce(app, EventType::MonitorDown, monitor, Some(&incident)).await
}

#[laravel::test]
async fn a_new_monitor_alerts_every_channel_including_later_ones(app: Application) -> laravel::Result<()> {
    let queue = queue::fake().only::<SendAlert>();
    let user = User::factory().create().await?;

    app.post("/monitors")
        .acting_as(&user)
        .json(json!({
            "name": "Router",
            "kind": "ping",
            "host": "10.0.0.1",
            "interval_seconds": 60,
            "timeout_seconds": 10,
        }))
        .await
        .assert_redirect();

    let monitor = Monitor::query().first_or_fail().await?;
    assert!(monitor.alert_all_channels);

    let first = NotificationChannel::factory().create().await?;
    let second = NotificationChannel::factory().create().await?;
    announce_outage(&app, &monitor).await?;

    queue.assert_pushed_times::<SendAlert>(2);
    queue.assert_pushed_where::<SendAlert>(|job| job.channel_id == first.id);
    queue.assert_pushed_where::<SendAlert>(|job| job.channel_id == second.id);

    Ok(())
}

#[laravel::test]
async fn the_form_saves_which_channels_a_monitor_alerts(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let chosen = NotificationChannel::factory().create().await?;
    NotificationChannel::factory().create().await?;
    let monitor = Monitor::factory().create().await?;

    app.put(format!("/monitors/{}", monitor.id))
        .acting_as(&user)
        .json(json!({
            "name": "Router",
            "kind": "ping",
            "host": "10.0.0.1",
            "interval_seconds": 60,
            "timeout_seconds": 10,
            "alert_all_channels": false,
            "notification_channel_ids": [chosen.id, laravel::str::uuid7()],
        }))
        .await
        .assert_redirect_to("/monitors");

    assert!(!Monitor::find_or_fail(monitor.id).await?.alert_all_channels);

    app.get(format!("/monitors/{}/edit", monitor.id))
        .acting_as(&user)
        .await
        .assert_inertia()
        .equals("monitor.alert_all_channels", false)
        .equals("monitor.notification_channel_ids", json!([chosen.id]))
        .has_count("channels", 2);

    Ok(())
}

#[laravel::test]
async fn only_the_selected_enabled_channels_are_alerted(app: Application) -> laravel::Result<()> {
    let queue = queue::fake().only::<SendAlert>();
    let selected = NotificationChannel::factory().create().await?;
    let selected_but_disabled = NotificationChannel::factory().disabled().create().await?;
    let other = NotificationChannel::factory().create().await?;
    let monitor = create!(Monitor::factory() { alert_all_channels: false }).await?;
    monitor
        .notification_channels()
        .attach([&selected, &selected_but_disabled])
        .await?;

    announce_outage(&app, &monitor).await?;

    queue.assert_pushed_times::<SendAlert>(1);
    queue.assert_pushed_where::<SendAlert>(|job| job.channel_id == selected.id);
    queue.assert_not_pushed_where::<SendAlert>(|job| job.channel_id == other.id);

    Ok(())
}

#[laravel::test]
async fn a_monitor_with_no_selected_channels_alerts_nobody(app: Application) -> laravel::Result<()> {
    let queue = queue::fake().only::<SendAlert>();
    NotificationChannel::factory().create().await?;
    let monitor = create!(Monitor::factory() { alert_all_channels: false }).await?;

    announce_outage(&app, &monitor).await?;

    queue.assert_nothing_pushed();

    Ok(())
}

#[laravel::test]
async fn deleting_a_selected_channel_leaves_the_monitor_alerting_the_rest(app: Application) -> laravel::Result<()> {
    let queue = queue::fake().only::<SendAlert>();
    let user = User::factory().create().await?;
    let kept = NotificationChannel::factory().create().await?;
    let deleted = NotificationChannel::factory().create().await?;
    let monitor = create!(Monitor::factory() { alert_all_channels: false }).await?;
    monitor.notification_channels().attach([&kept, &deleted]).await?;

    app.delete(format!("/notifications/{}", deleted.id))
        .acting_as(&user)
        .await
        .assert_redirect();

    app.get(format!("/monitors/{}/edit", monitor.id))
        .acting_as(&user)
        .await
        .assert_inertia()
        .equals("monitor.notification_channel_ids", json!([kept.id]));

    announce_outage(&app, &monitor).await?;

    queue.assert_pushed_times::<SendAlert>(1);
    queue.assert_pushed_where::<SendAlert>(|job| job.channel_id == kept.id);

    Ok(())
}

#[laravel::test]
async fn a_recovery_alert_reports_the_downtime(_app: Application) -> laravel::Result<()> {
    let monitor = create!(Monitor::factory() { name: "API", status: MonitorStatus::Up }).await?;
    let incident = create!(Incident {
        monitor: &monitor,
        started_at: laravel::now().minus(125.minutes()),
        resolved_at: laravel::now(),
    })
    .await?;

    let alert = Alert::for_incident(&monitor, &incident)?;

    assert_eq!(alert.event, "monitor.up");
    assert_eq!(alert.title, "API is up again");
    assert_eq!(alert.body, "Recovered after 2h 5m.");

    Ok(())
}

#[laravel::test]
async fn each_channel_kind_receives_the_alert_in_its_own_format(app: Application) -> laravel::Result<()> {
    let http = client::fake();
    let mail = mail::fake();
    let configs = [
        ChannelConfig::Slack {
            webhook_url: "https://hooks.slack.test/T1".into(),
        },
        ChannelConfig::Discord {
            webhook_url: "https://discord.test/api/webhooks/1".into(),
        },
        ChannelConfig::Telegram {
            bot_token: "123:abc".into(),
            chat_id: "-100".into(),
        },
        ChannelConfig::Webhook {
            url: "https://hooks.example.com/alerts".into(),
        },
        ChannelConfig::Email {
            to: "ops@example.com".into(),
        },
    ];

    for config in configs {
        let channel = NotificationChannel::factory().sending_to(config).create().await?;

        app.job(SendAlert {
            channel_id: channel.id,
            alert: Alert::test(),
            delivery_id: None,
        })
        .await
        .assert_succeeded();
    }

    http.assert_sent_count(4);
    http.assert_sent(|request: &Request| {
        request.url().contains("hooks.slack.test")
            && request.data()["text"]
                .as_str()
                .is_some_and(|text| text.contains("Test notification"))
    });
    http.assert_sent(|request: &Request| {
        request.url().contains("discord.test") && request.data()["embeds"][0]["title"] == "Test notification"
    });
    http.assert_sent(|request: &Request| {
        request.url().contains("api.telegram.org/bot123:abc/sendMessage") && request.data()["chat_id"] == "-100"
    });
    http.assert_sent(|request: &Request| {
        request.url().contains("hooks.example.com") && request.data()["event"] == "test"
    });
    mail.assert_sent_where::<AlertMail>(|sent| {
        sent.has_to("ops@example.com")
            && sent.subject() == "Test notification"
            && sent
                .text()
                .is_some_and(|text| text.contains("uppybase can reach this channel"))
            && sent
                .html()
                .is_some_and(|html| html.contains("Test notification") && html.contains("Sent at"))
    });
    http.assert_sent(|request: &Request| {
        request.url().contains("hooks.example.com") && request.data().get("checks").is_none()
    });

    Ok(())
}

async fn email_alert(app: &Application, monitor: &Monitor, incident: &Incident) -> laravel::Result<()> {
    let channel = NotificationChannel::factory()
        .sending_to(ChannelConfig::Email {
            to: "ops@example.com".into(),
        })
        .create()
        .await?;

    app.job(SendAlert {
        channel_id: channel.id,
        alert: Alert::for_incident(monitor, incident)?,
        delivery_id: None,
    })
    .await
    .assert_succeeded();

    Ok(())
}

#[laravel::test]
async fn a_down_email_shows_the_cause_and_escapes_monitor_input(app: Application) -> laravel::Result<()> {
    let mail = mail::fake();
    let monitor = create!(Monitor::factory() {
        name: "<script>alert(1)</script>",
        status: MonitorStatus::Down,
    })
    .await?;
    let incident = create!(Incident {
        monitor: &monitor,
        cause: "Expected <200>, got 503",
        started_at: laravel::now(),
    })
    .await?;

    email_alert(&app, &monitor, &incident).await?;

    mail.assert_sent_where::<AlertMail>(|sent| {
        let html = sent.html().unwrap_or_default();

        sent.subject() == "<script>alert(1)</script> is down"
            && sent.text().is_some_and(|text| text.contains("Expected <200>, got 503"))
            && !html.contains("<script>")
            && html.contains("&lt;script&gt;alert(1)&lt;/script&gt; is down")
            && html.contains("Expected &lt;200&gt;, got 503")
            && html.contains("HTTP https://example.com/health")
            && html.contains("Down since")
            && html.contains(&format!("/monitors/{}", monitor.id))
    });

    Ok(())
}

#[laravel::test]
async fn a_recovery_email_shows_how_long_the_monitor_was_down(app: Application) -> laravel::Result<()> {
    let mail = mail::fake();
    let monitor = create!(Monitor::factory() { name: "API", status: MonitorStatus::Up }).await?;
    let incident = create!(Incident {
        monitor: &monitor,
        started_at: laravel::now().minus(125.minutes()),
        resolved_at: laravel::now(),
    })
    .await?;

    email_alert(&app, &monitor, &incident).await?;

    mail.assert_sent_where::<AlertMail>(|sent| {
        let html = sent.html().unwrap_or_default();

        sent.subject() == "API is up again"
            && sent.text().is_some_and(|text| text.contains("Recovered after 2h 5m."))
            && html.contains("API recovered after 2h 5m of downtime.")
            && html.contains("Recovered at")
            && html.contains(&format!("/monitors/{}", monitor.id))
    });

    Ok(())
}

#[laravel::test]
async fn a_failing_channel_fails_the_job_so_it_can_retry(app: Application) -> laravel::Result<()> {
    let _http = client::fake().with("*", 500);
    let channel = NotificationChannel::factory().create().await?;

    app.job(SendAlert {
        channel_id: channel.id,
        alert: Alert::test(),
        delivery_id: None,
    })
    .await
    .assert_failed();

    Ok(())
}

#[laravel::test]
async fn a_monitor_that_stays_down_is_announced_again_every_reminder_period(app: Application) -> laravel::Result<()> {
    let events = event::fake();
    let queue = queue::fake().only::<SendAlert>();
    let _http = client::fake().with("example.com/health", 503);
    NotificationChannel::factory().create().await?;
    let monitor = create!(Monitor::factory() { status: MonitorStatus::Up, reminder_minutes: Some(30) }).await?;
    let silent = create!(Monitor::factory() { status: MonitorStatus::Up }).await?;
    let reminders = || {
        queue
            .pushed::<SendAlert>()
            .iter()
            .filter(|job| job.alert.event == "monitor.still_down")
            .count()
    };

    check(&app, &monitor).await?;
    check(&app, &silent).await?;
    app.travel(29.minutes());
    check(&app, &monitor).await?;
    app.command("workflow:recover").await.assert_successful();
    assert_eq!(reminders(), 0);

    app.travel(1.minutes());
    check(&app, &monitor).await?;
    check(&app, &silent).await?;
    app.command("workflow:recover").await.assert_successful();
    assert_eq!(reminders(), 1);
    let incident = monitor.incidents().first_or_fail().await?;
    queue.assert_pushed_where::<SendAlert>(|job| {
        job.alert.event == "monitor.still_down" && job.alert.incident_id == Some(incident.id)
    });

    // The period counts from the reminder, not from the start of the outage...
    app.travel(29.minutes());
    check(&app, &monitor).await?;
    app.command("workflow:recover").await.assert_successful();
    assert_eq!(reminders(), 1);

    app.travel(1.minutes());
    check(&app, &monitor).await?;
    app.command("workflow:recover").await.assert_successful();
    assert_eq!(reminders(), 2);
    events.assert_dispatched_times::<MonitorStatusChanged>(2);

    Ok(())
}

#[laravel::test]
async fn a_reminder_reaches_the_channels_unless_the_monitor_recovered(app: Application) -> laravel::Result<()> {
    let queue = queue::fake().only::<SendAlert>();
    NotificationChannel::factory().create().await?;
    let mut monitor =
        create!(Monitor::factory() { name: "API", status: MonitorStatus::Down, reminder_minutes: Some(125) }).await?;
    let mut open = create!(Incident {
        monitor: &monitor,
        cause: "Unexpected status 503",
        started_at: laravel::now(),
    })
    .await?;

    announce(&app, EventType::MonitorDown, &monitor, Some(&open)).await?;
    app.travel(125.minutes());
    app.command("workflow:recover").await.assert_successful();

    queue.assert_pushed_times::<SendAlert>(2);
    queue.assert_pushed_where::<SendAlert>(|job| {
        job.alert.event == "monitor.still_down"
            && job.alert.title == "API is still down"
            && job.alert.body == "Down for 2h 5m. Unexpected status 503"
            && job.alert.incident_id == Some(open.id)
    });

    update!(open {
        resolved_at: laravel::now()
    })
    .await?;
    update!(monitor {
        status: MonitorStatus::Up
    })
    .await?;
    announce(&app, EventType::MonitorUp, &monitor, Some(&open)).await?;
    app.travel(125.minutes());
    app.command("workflow:recover").await.assert_successful();

    queue.assert_pushed_times::<SendAlert>(3);
    queue.assert_pushed_where::<SendAlert>(|job| job.alert.event == "monitor.up");

    Ok(())
}

#[laravel::test]
async fn teams_ntfy_and_pagerduty_receive_the_alert_in_their_own_format(app: Application) -> laravel::Result<()> {
    let http = client::fake();
    let monitor = create!(Monitor::factory() { name: "API", status: MonitorStatus::Down }).await?;
    let incident = create!(Incident {
        monitor: &monitor,
        cause: "Unexpected status 503",
        started_at: laravel::now(),
    })
    .await?;
    let down = Alert::for_incident(&monitor, &incident)?;
    let configs = [
        ChannelConfig::Teams {
            webhook_url: "https://teams.test/workflows/1".into(),
        },
        ChannelConfig::Ntfy {
            url: "https://ntfy.test".into(),
            topic: "uptime".into(),
            access_token: Some("tk_secret".into()),
        },
        ChannelConfig::Pagerduty {
            routing_key: "R0UTING".into(),
        },
    ];

    for config in configs {
        let channel = NotificationChannel::factory().sending_to(config).create().await?;

        app.job(SendAlert {
            channel_id: channel.id,
            alert: down.clone(),
            delivery_id: None,
        })
        .await
        .assert_succeeded();
    }

    http.assert_sent_count(3);
    http.assert_sent(|request: &Request| {
        let card = &request.data()["attachments"][0];

        request.url().contains("teams.test")
            && card["contentType"] == "application/vnd.microsoft.card.adaptive"
            && card["content"]["body"][0]["text"] == "API is down"
    });
    http.assert_sent(|request: &Request| {
        request.url() == "https://ntfy.test/"
            && request.data()["topic"] == "uptime"
            && request.data()["title"] == "API is down"
            && request.data()["priority"] == 5
            && request.has_header("authorization", "Bearer tk_secret")
    });
    http.assert_sent(|request: &Request| {
        request.url().contains("events.pagerduty.com/v2/enqueue")
            && request.data()["routing_key"] == "R0UTING"
            && request.data()["event_action"] == "trigger"
            && request.data()["dedup_key"] == format!("uppybase-{}", incident.id)
            && request.data()["payload"]["severity"] == "critical"
    });

    Ok(())
}

#[laravel::test]
async fn a_recovery_resolves_the_pagerduty_incident_the_outage_opened(app: Application) -> laravel::Result<()> {
    let http = client::fake();
    let monitor = create!(Monitor::factory() { status: MonitorStatus::Up }).await?;
    let incident = create!(Incident {
        monitor: &monitor,
        started_at: laravel::now().minus(5.minutes()),
        resolved_at: laravel::now(),
    })
    .await?;
    let channel = NotificationChannel::factory()
        .sending_to(ChannelConfig::Pagerduty {
            routing_key: "R0UTING".into(),
        })
        .create()
        .await?;

    app.job(SendAlert {
        channel_id: channel.id,
        alert: Alert::for_incident(&monitor, &incident)?,
        delivery_id: None,
    })
    .await
    .assert_succeeded();

    http.assert_sent(|request: &Request| {
        request.data()["event_action"] == "resolve"
            && request.data()["dedup_key"] == format!("uppybase-{}", incident.id)
            && request.data().get("payload").is_none()
    });

    Ok(())
}

/// What happens to one monitor, as the alerts that go out about it: down, a certificate that runs out, up again.
async fn outage_alerts(name: &str, cause: &str) -> laravel::Result<[Alert; 3]> {
    let monitor = create!(Monitor::factory() { name, status: MonitorStatus::Down }).await?;
    let mut incident = create!(Incident {
        monitor: &monitor,
        cause,
        started_at: laravel::now(),
    })
    .await?;
    let down = Alert::for_incident(&monitor, &incident)?;
    let warning = Alert::certificate_expiring(&monitor, laravel::now().plus(5.days()).timestamp())?;
    update!(incident {
        resolved_at: laravel::now()
    })
    .await?;
    let up = Alert::recovery(&monitor, &(&incident).into())?;

    Ok([down, warning, up])
}

async fn send(app: &Application, config: ChannelConfig, alerts: &[Alert]) -> laravel::Result<()> {
    let channel = NotificationChannel::factory().sending_to(config).create().await?;

    for alert in alerts {
        app.job(SendAlert {
            channel_id: channel.id,
            alert: alert.clone(),
            delivery_id: None,
        })
        .await
        .assert_succeeded();
    }

    Ok(())
}

fn hears(http: &client::HttpFake, url: &str, matches: impl Fn(&Request, &serde_json::Value) -> bool) {
    http.assert_sent(|request: &Request| request.url() == url && matches(request, &request.data()));
}

#[laravel::test]
async fn gotify_gets_a_priority_a_link_and_the_token_in_a_header(app: Application) -> laravel::Result<()> {
    let http = client::fake();
    let alerts = outage_alerts("API", "Unexpected status 503").await?;
    let link = alerts[0].url.clone().unwrap();

    let gotify = ChannelConfig::Gotify {
        url: "https://push.test/gotify/".into(),
        access_token: "A-secret-token".into(),
    };
    send(&app, gotify.clone(), &alerts).await?;
    send(&app, gotify, &[Alert::test()]).await?;

    let url = "https://push.test/gotify/message";
    http.assert_sent_count(4);
    hears(&http, url, |request, data| {
        request.has_header("x-gotify-key", "A-secret-token")
            && data["title"] == "API is down"
            && data["message"] == "Unexpected status 503"
            && data["priority"] == 8
            && data["extras"]["client::notification"]["click"]["url"] == link.as_str()
    });
    hears(&http, url, |_, data| {
        data["title"] == "The certificate of API expires in 5 days" && data["priority"] == 5
    });
    hears(&http, url, |_, data| {
        data["title"] == "API is up again" && data["priority"] == 3
    });
    hears(&http, url, |_, data| {
        data["title"] == "Test notification" && data.get("extras").is_none()
    });

    Ok(())
}

#[laravel::test]
async fn mattermost_gets_a_colored_post_that_calls_nobody(app: Application) -> laravel::Result<()> {
    let http = client::fake();
    let alerts = outage_alerts("@channel *API*", "Found @here and <!all> instead of [ok](x)").await?;
    let link = alerts[0].url.clone().unwrap();

    let url = "https://chat.test/hooks/abc123";
    send(
        &app,
        ChannelConfig::Mattermost {
            webhook_url: url.into(),
        },
        &alerts,
    )
    .await?;

    http.assert_sent_count(3);
    hears(&http, url, |_, data| {
        let attachment = &data["attachments"][0];

        data["text"] == "🔴 **@\u{200B}channel \\*API\\* is down**"
            && attachment["text"] == "Found @\u{200B}here and <\u{200B}!all> instead of \\[ok](x)"
            && attachment["color"] == "#f87171"
            && attachment["title"] == "Open monitor"
            && attachment["title_link"] == link.as_str()
    });
    hears(&http, url, |_, data| data["attachments"][0]["color"] == "#fbbf24");
    hears(&http, url, |_, data| data["attachments"][0]["color"] == "#34d399");

    Ok(())
}

#[laravel::test]
async fn google_chat_keeps_an_outage_and_its_recovery_in_one_thread(app: Application) -> laravel::Result<()> {
    let http = client::fake();
    let alerts = outage_alerts("API", "Found <users/all>").await?;
    let thread = format!("uppybase-{}", alerts[0].incident_id.unwrap());
    let certificate = format!("uppybase-certificate-{}", alerts[1].certificate_of.unwrap());

    let webhook_url = "https://chat.googleapis.com/v1/spaces/AAA/messages?key=k&token=t".to_owned();
    let url = format!("{webhook_url}&messageReplyOption=REPLY_MESSAGE_FALLBACK_TO_NEW_THREAD");
    send(&app, ChannelConfig::GoogleChat { webhook_url }, &alerts).await?;

    http.assert_sent_count(3);
    let says = |data: &serde_json::Value, text: &str| data["text"].as_str().is_some_and(|sent| sent.contains(text));
    hears(&http, &url, |_, data| {
        says(data, "🔴 API is down\nFound <\u{200B}users/all>\nhttp") && data["thread"]["threadKey"] == thread
    });
    hears(&http, &url, |_, data| {
        says(data, "🟢 API is up again") && data["thread"]["threadKey"] == thread
    });
    hears(&http, &url, |_, data| {
        says(data, "🟠 The certificate of API") && data["thread"]["threadKey"] == certificate
    });

    Ok(())
}

#[laravel::test]
async fn pushover_sounds_louder_for_an_outage_and_until_confirmed_when_asked(app: Application) -> laravel::Result<()> {
    let http = client::fake();
    // Counted in characters: each of these takes four bytes.
    let alerts = outage_alerts("API", &"🔥".repeat(1_100)).await?;
    let config = |emergency: bool| ChannelConfig::Pushover {
        access_token: "app-token".into(),
        user_key: "user-key".into(),
        device: emergency.then(|| "phone".into()),
        emergency,
    };

    let url = "https://api.pushover.net/1/messages.json";
    send(&app, config(false), &alerts).await?;
    http.assert_sent_count(3);
    hears(&http, url, |_, data| {
        data["token"] == "app-token"
            && data["user"] == "user-key"
            && data["title"] == "API is down"
            && data["message"] == format!("{}…", "🔥".repeat(1_023))
            && data["url"] == alerts[0].url.as_deref().unwrap()
            && data["timestamp"] == alerts[0].occurred_at.as_second()
            && data["priority"] == 1
            && data.get("retry").is_none()
            && data.get("device").is_none()
    });
    hears(&http, url, |_, data| {
        data["title"] == "The certificate of API expires in 5 days" && data["priority"] == 0
    });
    hears(&http, url, |_, data| {
        data["title"] == "API is up again" && data["priority"] == 0
    });

    let http = client::fake();
    send(&app, config(true), &alerts).await?;
    hears(&http, url, |_, data| {
        data["priority"] == 2 && data["retry"] == 60 && data["expire"] == 3600 && data["device"] == "phone"
    });
    hears(&http, url, |_, data| {
        data["title"] == "API is up again" && data["priority"] == 0 && data.get("expire").is_none()
    });

    Ok(())
}

#[laravel::test]
async fn matrix_gets_one_message_per_delivery_with_its_html_escaped(app: Application) -> laravel::Result<()> {
    let monitor = create!(Monitor::factory() { name: "A&B", status: MonitorStatus::Down }).await?;
    let incident = create!(Incident {
        monitor: &monitor,
        cause: "Found <img src=\"x\"> @room",
        started_at: laravel::now(),
    })
    .await?;
    let channel = NotificationChannel::factory()
        .sending_to(ChannelConfig::Matrix {
            homeserver: "https://matrix.test/".into(),
            room_id: "!ops:matrix.test".into(),
            access_token: "matrix-secret".into(),
        })
        .create()
        .await?;
    let delivery = queued(&channel, &incident).await?;
    let alert = Alert::for_incident(&monitor, &incident)?;
    let job = || SendAlert {
        channel_id: channel.id,
        alert: alert.clone(),
        delivery_id: Some(delivery.id),
    };

    let url = format!(
        "https://matrix.test/_matrix/client/v3/rooms/%21ops%3Amatrix.test/send/m.room.message/{}",
        delivery.id
    );
    let link = alert.url.as_deref().unwrap();
    let formatted = format!(
        "🔴 <strong>A&amp;B is down</strong><br>Found &lt;img src=&quot;x&quot;&gt; @room<br><a href=\"{link}\">Open monitor</a>"
    );
    let heard = |request: &Request, data: &serde_json::Value| {
        request.method() == "PUT"
            && request.has_header("authorization", "Bearer matrix-secret")
            && data["msgtype"] == "m.text"
            && data["body"] == format!("🔴 A&B is down\nFound <img src=\"x\"> @room\n{link}")
            && data["formatted_body"] == formatted
            && data["m.mentions"] == json!({})
    };

    // The second attempt names the same transaction, which the server recognizes.
    {
        let http = client::fake().with("*", 502);
        app.job(job()).attempt(1).await.assert_failed();
        hears(&http, &url, heard);
    }
    let http = client::fake();
    app.job(job()).attempt(2).await.assert_succeeded();
    http.assert_sent_count(1);
    hears(&http, &url, heard);

    Ok(())
}

#[laravel::test]
async fn apprise_gets_the_kind_of_news_and_the_tags(app: Application) -> laravel::Result<()> {
    let http = client::fake();
    let alerts = outage_alerts("API", "Unexpected status 503").await?;
    let link = alerts[0].url.clone().unwrap();
    let config = |tags: Option<&str>, password: Option<&str>| ChannelConfig::Apprise {
        url: "https://apprise.test/".into(),
        config_key: "ops-key".into(),
        tags: tags.map(Into::into),
        username: password.map(|_| "ops".into()),
        password: password.map(Into::into),
    };

    let url = "https://apprise.test/notify/ops-key";
    send(&app, config(Some("ops, oncall"), Some("pass")), &alerts).await?;
    send(&app, config(None, None), &[Alert::test()]).await?;

    http.assert_sent_count(4);
    hears(&http, url, |request, data| {
        request.has_header("authorization", "Basic b3BzOnBhc3M=")
            && data["title"] == "API is down"
            && data["body"] == format!("Unexpected status 503\n{link}")
            && data["type"] == "failure"
            && data["format"] == "text"
            && data["tag"] == "ops, oncall"
    });
    hears(&http, url, |_, data| data["type"] == "warning");
    hears(&http, url, |_, data| data["type"] == "success");
    hears(&http, url, |request, data| {
        data["type"] == "info" && data.get("tag").is_none() && request.header("authorization").is_none()
    });

    Ok(())
}

#[laravel::test]
async fn an_apprise_server_that_does_not_know_the_key_did_not_deliver(app: Application) -> laravel::Result<()> {
    let _http = client::fake().with("*", 204);
    let channel = NotificationChannel::factory()
        .sending_to(ChannelConfig::Apprise {
            url: "https://apprise.test".into(),
            config_key: "ops-key".into(),
            tags: None,
            username: None,
            password: None,
        })
        .create()
        .await?;

    app.job(SendAlert {
        channel_id: channel.id,
        alert: Alert::test(),
        delivery_id: None,
    })
    .await
    .assert_failed();

    Ok(())
}

/// Records a passing check that saw a certificate with this many days left.
async fn see_certificate(monitor: &Monitor, days_left: i64) -> laravel::Result<Monitor> {
    let outcome = Outcome {
        connection: Connection {
            certificate_expires_at: Some(laravel::now().timestamp().plus(days_left.days())),
            ..Connection::default()
        },
        ..Outcome::up(Some(120), None)
    };

    monitors::record(Monitor::find_or_fail(monitor.id).await?, outcome).await
}

#[laravel::test]
async fn an_expiring_certificate_warns_once_and_a_renewal_is_announced(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let events = event::fake();
    let monitor = create!(Monitor::factory() { certificate_warning_days: 14 }).await?;

    see_certificate(&monitor, 30).await?;
    events.assert_not_dispatched::<CertificateExpiring>();

    let seen = see_certificate(&monitor, 10).await?;
    see_certificate(&monitor, 9).await?;
    events.assert_dispatched_times::<CertificateExpiring>(1);
    events.assert_dispatched_where::<CertificateExpiring>(|event| event.monitor_id == monitor.id);
    // The site still answers, so the warning opens no incident.
    assert_eq!(seen.status, MonitorStatus::Up);
    app.assert_database_count("incidents", 0).await;
    events.assert_not_dispatched::<MonitorStatusChanged>();
    events.assert_not_dispatched::<CertificateRenewed>();

    see_certificate(&monitor, 90).await?;
    see_certificate(&monitor, 89).await?;
    events.assert_dispatched_times::<CertificateRenewed>(1);

    // The next certificate gets a warning of its own.
    see_certificate(&monitor, 3).await?;
    events.assert_dispatched_times::<CertificateExpiring>(2);

    Ok(())
}

#[laravel::test]
async fn a_monitor_without_a_certificate_warning_stays_quiet(_app: Application) -> laravel::Result<()> {
    let events = event::fake();
    let monitor = Monitor::factory().create().await?;

    see_certificate(&monitor, 2).await?;

    events.assert_not_dispatched::<CertificateExpiring>();

    Ok(())
}

#[laravel::test]
async fn a_certificate_warning_reaches_the_channels(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let queue = queue::fake().only::<SendAlert>();
    let monitor = create!(Monitor::factory() {
        name: "Website",
        status: MonitorStatus::Up,
        certificate_expires_at: laravel::now().plus(9.days()),
    })
    .await?;
    let channel = NotificationChannel::factory().create().await?;

    announce(&app, EventType::CertificateExpiring, &monitor, None).await?;

    queue.assert_pushed_times::<SendAlert>(1);
    queue.assert_pushed_where::<SendAlert>(|job| {
        job.channel_id == channel.id
            && job.alert.event == "certificate.expiring"
            && job.alert.title == "The certificate of Website expires in 9 days"
            && job.alert.incident_id.is_none()
    });

    Ok(())
}

#[laravel::test]
async fn certificate_emails_say_the_monitor_is_still_up(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let mail = mail::fake();
    let monitor = create!(Monitor::factory() { name: "Website", status: MonitorStatus::Up }).await?;
    let channel = NotificationChannel::factory()
        .sending_to(ChannelConfig::Email {
            to: "ops@example.com".into(),
        })
        .create()
        .await?;
    let expires_at = laravel::now().timestamp().plus(9.days());

    for alert in [
        Alert::certificate_expiring(&monitor, expires_at)?,
        Alert::certificate_renewed(&monitor, expires_at)?,
    ] {
        app.job(SendAlert {
            channel_id: channel.id,
            alert,
            delivery_id: None,
        })
        .await
        .assert_succeeded();
    }

    mail.assert_sent_where::<AlertMail>(|sent| {
        let html = sent.html().unwrap_or_default();

        sent.subject() == "The certificate of Website expires in 9 days"
            && html.contains("Website itself is still up")
            && html.contains(&format!("/monitors/{}", monitor.id))
    });
    mail.assert_sent_where::<AlertMail>(|sent| {
        sent.subject() == "The certificate of Website was renewed"
            && sent.html().unwrap_or_default().contains("The new one is valid until")
    });

    Ok(())
}

#[laravel::test]
async fn a_renewal_resolves_the_pagerduty_warning_the_certificate_opened(app: Application) -> laravel::Result<()> {
    let http = client::fake();
    let monitor = create!(Monitor::factory() { status: MonitorStatus::Up }).await?;
    let channel = NotificationChannel::factory()
        .sending_to(ChannelConfig::Pagerduty {
            routing_key: "R0UTING".into(),
        })
        .create()
        .await?;
    let expires_at = laravel::now().timestamp().plus(9.days());
    let dedup_key = format!("uppybase-certificate-{}", monitor.id);

    for alert in [
        Alert::certificate_expiring(&monitor, expires_at)?,
        Alert::certificate_renewed(&monitor, expires_at)?,
    ] {
        app.job(SendAlert {
            channel_id: channel.id,
            alert,
            delivery_id: None,
        })
        .await
        .assert_succeeded();
    }

    http.assert_sent(|request: &Request| {
        request.data()["event_action"] == "trigger"
            && request.data()["dedup_key"] == dedup_key
            && request.data()["payload"]["severity"] == "warning"
    });
    http.assert_sent(|request: &Request| {
        request.data()["event_action"] == "resolve" && request.data()["dedup_key"] == dedup_key
    });

    Ok(())
}

#[laravel::test]
async fn changing_the_certificate_warning_is_not_mistaken_for_a_renewal(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let events = event::fake();
    let user = User::factory().create().await?;
    let monitor = create!(Monitor::factory() { certificate_warning_days: 30 }).await?;
    see_certificate(&monitor, 20).await?;

    app.put(format!("/monitors/{}", monitor.id))
        .acting_as(&user)
        .json(json!({
            "name": "Website",
            "kind": "http",
            "interval_seconds": 60,
            "timeout_seconds": 10,
            "url": "https://example.com/health",
            "certificate_warning_days": 7,
        }))
        .await
        .assert_redirect();
    see_certificate(&monitor, 20).await?;

    events.assert_dispatched_times::<CertificateExpiring>(1);
    events.assert_not_dispatched::<CertificateRenewed>();

    Ok(())
}

#[laravel::test]
async fn an_alert_that_arrives_is_noted_on_its_incident(app: Application) -> laravel::Result<()> {
    let _http = client::fake();
    let monitor = create!(Monitor::factory() { status: MonitorStatus::Down }).await?;
    let incident = create!(Incident {
        monitor_id: monitor.id,
        cause: "Timed out",
        started_at: laravel::now(),
    })
    .await?;
    let channel = create!(NotificationChannel::factory() { name: "Ops webhook" }).await?;
    let delivery = queued(&channel, &incident).await?;

    app.job(SendAlert {
        channel_id: channel.id,
        alert: Alert::for_incident(&monitor, &incident)?,
        delivery_id: Some(delivery.id),
    })
    .await
    .assert_succeeded();

    let delivery = AlertDelivery::find_or_fail(delivery.id).await?;
    assert_eq!(delivery.status, DeliveryStatus::Sent);
    assert_eq!(delivery.error, None);
    assert_eq!(AlertDelivery::query().count().await?, 1);

    Ok(())
}

#[laravel::test]
async fn the_newer_channels_get_the_message_of_a_job_but_not_its_output(app: Application) -> laravel::Result<()> {
    let monitor = create!(Monitor::factory().push() { name: "Backups", status: MonitorStatus::Up, retries: 0 }).await?;
    app.post(format!(
        "/api/push/{}/fail?msg=diskfull",
        monitor.push_token.as_deref().unwrap()
    ))
    .body("password=hunter2")
    .await
    .assert_ok();
    let incident = monitor.incidents().first_or_fail().await?;
    let alert = Alert::for_incident(&Monitor::find_or_fail(monitor.id).await?, &incident)?;

    let http = client::fake();
    let url = || "https://channel.test".to_owned();
    let secret = || "secret".to_owned();
    let channels = [
        ChannelConfig::Gotify {
            url: url(),
            access_token: secret(),
        },
        ChannelConfig::Mattermost { webhook_url: url() },
        ChannelConfig::GoogleChat {
            webhook_url: format!("{}/?key=k", url()),
        },
        ChannelConfig::Pushover {
            access_token: secret(),
            user_key: secret(),
            device: None,
            emergency: false,
        },
        ChannelConfig::Matrix {
            homeserver: url(),
            room_id: "!room:channel.test".into(),
            access_token: secret(),
        },
        ChannelConfig::Apprise {
            url: url(),
            config_key: "team".into(),
            tags: None,
            username: None,
            password: None,
        },
    ];

    for (sent, config) in channels.into_iter().enumerate() {
        send(&app, config, std::slice::from_ref(&alert)).await?;
        http.assert_sent_count(sent + 1);
    }
    http.assert_not_sent(|request: &Request| !request.data().to_string().contains("diskfull"));
    http.assert_not_sent(|request: &Request| request.data().to_string().contains("hunter2"));

    Ok(())
}

#[laravel::test]
async fn an_alert_that_never_arrives_is_noted_without_the_channels_secret(app: Application) -> laravel::Result<()> {
    let _http = client::fake().with("*", 500);
    let monitor = create!(Monitor::factory() { status: MonitorStatus::Down }).await?;
    let incident = create!(Incident {
        monitor_id: monitor.id,
        cause: "Timed out",
        started_at: laravel::now(),
    })
    .await?;
    let channel = NotificationChannel::factory()
        .sending_to(ChannelConfig::Slack {
            webhook_url: "https://hooks.slack.test/T1/secret".into(),
        })
        .create()
        .await?;
    let delivery = queued(&channel, &incident).await?;

    app.job(SendAlert {
        channel_id: channel.id,
        alert: Alert::for_incident(&monitor, &incident)?,
        delivery_id: Some(delivery.id),
    })
    .attempt(u32::try_from(channel.retry_attempts).unwrap_or(1))
    .await
    .assert_failed();

    let delivery = AlertDelivery::find_or_fail(delivery.id).await?;
    assert_eq!(delivery.status, DeliveryStatus::Failed);
    let error = delivery.error.expect("the failure is kept");
    assert!(error.contains("500"), "{error}");
    assert!(!error.contains("hooks.slack.test"), "{error}");

    // Deleting the channel keeps what happened on the incident.
    let name = channel.name.clone();
    channel.delete().await?;
    let delivery = AlertDelivery::query().first_or_fail().await?;
    assert_eq!(delivery.notification_channel_id, None);
    assert_eq!(delivery.channel_name, name);

    Ok(())
}

async fn queued(channel: &NotificationChannel, incident: &Incident) -> laravel::Result<AlertDelivery> {
    create!(AlertDelivery {
        notification_channel_id: Some(channel.id),
        channel_name: channel.name.clone(),
        channel_kind: channel.kind,
        incident_id: Some(incident.id),
        event: "monitor.down",
        kind: DeliveryKind::Alert,
        status: DeliveryStatus::Queued,
        created_at: laravel::now(),
    })
    .await
}
