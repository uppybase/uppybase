use app::actions::alerts::Alert;
use app::automations::catalog::NodeKind;
use app::automations::events::{self, EventType};
use app::automations::flows::{self, NewFlow};
use app::automations::limits::{self, Outages};
use app::automations::matching;
use app::automations::runtime;
use app::automations::templates::Chain;
use app::jobs::{MatchFlows, SendAlert};
use app::mail::{AlertMail, AlertingFailed, AlertsPaused, ChannelFailed};
use app::models::{
    AlertDelivery, AlertSummary, AlertingSettings, ChannelConfig, DeliveryKind, DeliveryStatus, Flow, FlowOrigin,
    FlowRun, HoldReason, Incident, LogEntry, Monitor, MonitorStatus, NotificationChannel, RunStatus, User,
};
use app::workflows::RunFlow;
use laravel::http::client;
use laravel::model::{create, update};
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use laravel::{mail, queue};
use serde_json::Value;

/// The only flow there is: it tells the monitor's channels when a monitor goes down.
async fn alerting_flow(limits: (Option<i32>, Option<i32>)) -> laravel::Result<Flow> {
    Flow::query().delete().await?;

    let mut chain = Chain::default();
    chain.add("trigger", NodeKind::MonitorDown, None);
    chain.add(
        "notify",
        NodeKind::Notify,
        Some(json!({ "targets": { "kind": "monitor_channels" }, "message": null })),
    );
    chain.add(
        "again",
        NodeKind::Notify,
        Some(json!({ "targets": { "kind": "monitor_channels" }, "message": null })),
    );

    let mut flow = flows::create(NewFlow {
        name: "Down alerts".into(),
        graph: chain.into_graph(),
        origin: FlowOrigin::Custom,
        template_key: None,
        created_by: None,
    })
    .await?;
    assert!(flows::publish(&mut flow, None).await?.is_ok(), "the graph has issues");
    update!(flow {
        max_alerts_per_run: limits.0,
        max_runs_per_hour: limits.1,
    })
    .await?;

    Ok(flow)
}

async fn channel(name: &str, limit: Option<(i32, i32)>) -> laravel::Result<NotificationChannel> {
    create!(NotificationChannel::factory() {
        name,
        rate_limit_count: limit.map(|(count, _)| count),
        rate_limit_window_seconds: limit.map_or(600, |(_, window)| window),
    })
    .await
}

async fn install_limit(max: Option<i32>) -> laravel::Result<()> {
    let mut settings = AlertingSettings::current().await?;
    update!(settings {
        max_alerts_per_hour: max
    })
    .await?;

    Ok(())
}

/// A monitor goes down and its event goes through the flows.
async fn go_down(app: &Application, name: &str) -> laravel::Result<Monitor> {
    let monitor = create!(Monitor::factory() { name, status: MonitorStatus::Down }).await?;
    let incident = create!(Incident {
        monitor: &monitor,
        cause: "Unexpected status 503",
        started_at: laravel::now(),
    })
    .await?;
    let event = events::store(EventType::MonitorDown, &monitor, Some(&incident)).await?;

    app.job(MatchFlows { event_id: event.id }).await.assert_succeeded();

    Ok(monitor)
}

async fn held(reason: HoldReason) -> laravel::Result<u64> {
    AlertDelivery::query()
        .filter(AlertDelivery::status.eq(DeliveryStatus::Held) & AlertDelivery::held_by.eq(reason))
        .count()
        .await
}

fn summaries(queue: &queue::QueueFake) -> Vec<Alert> {
    queue
        .pushed::<SendAlert>()
        .iter()
        .filter(|job| job.alert.event == "alerts.held")
        .map(|job| job.alert.clone())
        .collect()
}

async fn output_of(node: &str) -> laravel::Result<Value> {
    let step = app::models::FlowRunStep::query()
        .filter(app::models::FlowRunStep::node_id.eq(node))
        .order_by(app::models::FlowRunStep::started_at.desc())
        .first_or_fail()
        .await?;

    Ok(step.output.unwrap_or_default())
}

#[laravel::test]
async fn a_channel_over_its_limit_holds_alerts_and_gets_one_summary_of_them(app: Application) -> laravel::Result<()> {
    let queue = queue::fake().only::<SendAlert>();
    alerting_flow((None, None)).await?;
    install_limit(None).await?;
    let ops = channel("Ops", Some((3, 600))).await?;
    channel("Pager", None).await?;

    // Each outage alerts both channels twice. Ops takes three alerts per ten minutes.
    go_down(&app, "API").await?;
    go_down(&app, "Shop").await?;
    go_down(&app, "Blog").await?;

    // Everything pushed for Ops, the summary included.
    let to_ops = |queue: &queue::QueueFake| {
        queue
            .pushed::<SendAlert>()
            .iter()
            .filter(|job| job.channel_id == ops.id)
            .count()
    };
    assert_eq!(to_ops(&queue), 3);
    queue.assert_pushed_times::<SendAlert>(9);
    assert_eq!(held(HoldReason::ChannelLimit).await?, 3);
    assert_eq!(
        output_of("again").await?,
        json!({ "sent_to": ["Pager"], "held": ["Ops"], "held_by": "channel_limit" })
    );

    // Nothing is summed up before the window is over.
    app.travel(9.minutes());
    limits::send_due_summaries().await?;
    assert!(summaries(&queue).is_empty());

    app.travel(1.minutes());
    limits::send_due_summaries().await?;
    limits::send_due_summaries().await?;

    let sent = summaries(&queue);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].title, "3 alerts were held back");
    assert!(
        sent[0].body.contains("They were about: Shop, Blog."),
        "{}",
        sent[0].body
    );
    queue.assert_pushed_where::<SendAlert>(|job| job.alert.event == "alerts.held" && job.channel_id == ops.id);

    let summary = AlertDelivery::query()
        .filter(AlertDelivery::kind.eq(DeliveryKind::Summary))
        .first_or_fail()
        .await?;
    assert_eq!(summary.status, DeliveryStatus::Queued);
    assert_eq!(summary.notification_channel_id, Some(ops.id));

    // The summary does not count against the limit, and the next window starts a summary of its own.
    go_down(&app, "Worker").await?;
    assert_eq!(to_ops(&queue), 6);
    assert_eq!(AlertSummary::query().count().await?, 1);

    go_down(&app, "Cron").await?;
    go_down(&app, "Mail").await?;
    app.travel(10.minutes());
    limits::send_due_summaries().await?;

    let sent = summaries(&queue);
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[1].title, "3 alerts were held back");

    Ok(())
}

#[laravel::test]
async fn a_summary_names_ten_monitors_and_counts_the_rest(_app: Application) -> laravel::Result<()> {
    let names: Vec<String> = (1..=13).map(|number| format!("Monitor {number}")).collect();

    let alert = Alert::held_back(40, &names, &Outages::default())?;

    assert_eq!(alert.title, "40 alerts were held back");
    assert!(alert.body.contains("Monitor 10 and 3 more."), "{}", alert.body);
    assert!(!alert.body.contains("Monitor 11"), "{}", alert.body);
    assert!(alert.url.is_some_and(|url| url.ends_with("/alerting/limits")));
    assert_eq!(
        Alert::held_back(1, &names[..1], &Outages::default())?.title,
        "1 alert was held back"
    );

    Ok(())
}

#[laravel::test]
async fn a_summary_reaches_every_kind_of_channel(app: Application) -> laravel::Result<()> {
    let http = client::fake();
    let mail = mail::fake();
    let alert = Alert::held_back(12, &["API".to_owned(), "Shop".to_owned()], &Outages::default())?;
    let configs = [
        ChannelConfig::Email {
            to: "ops@example.com".into(),
        },
        ChannelConfig::Slack {
            webhook_url: "https://hooks.slack.com/services/T1/B1/x".into(),
        },
        ChannelConfig::Discord {
            webhook_url: "https://discord.com/api/webhooks/1/x".into(),
        },
        ChannelConfig::Telegram {
            bot_token: "123:x".into(),
            chat_id: "-100".into(),
        },
        ChannelConfig::Teams {
            webhook_url: "https://example.webhook.office.com/x".into(),
        },
        ChannelConfig::Ntfy {
            url: "https://ntfy.sh".into(),
            topic: "ops".into(),
            access_token: None,
        },
        ChannelConfig::Pagerduty {
            routing_key: "R0UTING".into(),
        },
        ChannelConfig::Webhook {
            url: "https://hooks.example.com/alerts".into(),
        },
    ];

    for config in configs {
        let channel = NotificationChannel::factory().sending_to(config).create().await?;

        app.job(SendAlert {
            channel_id: channel.id,
            alert: alert.clone(),
            delivery_id: None,
        })
        .await
        .assert_succeeded();
    }

    mail.assert_sent_where::<AlertMail>(|sent| {
        sent.has_to("ops@example.com")
            && sent.subject() == "12 alerts were held back"
            && sent.html().unwrap_or_default().contains("API, Shop")
    });
    http.assert_sent_count(7);
    http.assert_sent(|request: &client::Request| {
        request.url().contains("hooks.example.com")
            && request.data()["event"] == "alerts.held"
            && request.data()["title"] == "12 alerts were held back"
    });
    // A page about held alerts must not resolve or join the page of an incident.
    http.assert_sent(|request: &client::Request| {
        request.data()["event_action"] == "trigger" && request.data()["dedup_key"] == "uppybase-alerts-held"
    });

    Ok(())
}

#[laravel::test]
async fn a_run_holds_what_goes_over_its_own_limit(app: Application) -> laravel::Result<()> {
    let queue = queue::fake().only::<SendAlert>();
    alerting_flow((Some(3), None)).await?;
    install_limit(None).await?;
    channel("Ops", None).await?;
    channel("Pager", None).await?;

    // The run would send four alerts and may send three.
    go_down(&app, "API").await?;

    queue.assert_pushed_times::<SendAlert>(3);
    assert_eq!(held(HoldReason::FlowLimit).await?, 1);
    let output = output_of("again").await?;
    assert_eq!(output["held_by"], "flow_limit");
    assert_eq!(output["sent_to"].as_array().map(Vec::len), Some(1));
    assert_eq!(output["held"].as_array().map(Vec::len), Some(1));

    // Another run has a budget of its own.
    go_down(&app, "Shop").await?;
    queue.assert_pushed_times::<SendAlert>(6);

    // The channel that missed alerts has no window of its own and hears of them ten minutes on.
    app.travel(10.minutes());
    limits::send_due_summaries().await?;
    let sent = summaries(&queue);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].title, "2 alerts were held back");
    assert!(sent[0].body.contains("They were about: API, Shop."), "{}", sent[0].body);

    Ok(())
}

#[laravel::test]
async fn the_installation_limit_holds_everything_and_tells_the_admins_once(app: Application) -> laravel::Result<()> {
    let queue = queue::fake().only::<SendAlert>();
    let mail = mail::fake();
    let admin = User::factory().create().await?;
    User::factory().viewer().create().await?;
    alerting_flow((None, None)).await?;
    install_limit(Some(10)).await?;
    let ops = channel("Ops", None).await?;

    // Two alerts per outage: the sixth outage is the first that finds the ten of this hour used up.
    for name in ["A", "B", "C", "D", "E", "F", "G"] {
        go_down(&app, name).await?;
    }

    queue.assert_pushed_times::<SendAlert>(10);
    assert_eq!(held(HoldReason::GlobalLimit).await?, 4);
    assert_eq!(
        output_of("again").await?,
        json!({ "sent_to": [], "held": ["Ops"], "held_by": "global_limit" })
    );
    mail.assert_queued_times::<AlertsPaused>(1);
    mail.assert_queued_where::<AlertsPaused>(|sent| {
        sent.has_to(&admin.email) && sent.subject().starts_with("Alerts are paused on uppybase")
    });
    assert!(AlertingSettings::current().await?.tripped_lately().is_some());

    // The channel hears what it missed when the hour is over, not before.
    app.travel(59.minutes());
    limits::send_due_summaries().await?;
    assert!(summaries(&queue).is_empty());

    app.travel(1.minutes());
    limits::send_due_summaries().await?;
    let sent = summaries(&queue);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].title, "4 alerts were held back");
    assert!(sent[0].body.contains("They were about: F, G."), "{}", sent[0].body);
    queue.assert_pushed_where::<SendAlert>(|job| job.alert.event == "alerts.held" && job.channel_id == ops.id);

    // An hour on the alerts flow again, and reaching the limit once more is news again.
    go_down(&app, "H").await?;
    queue.assert_pushed_times::<SendAlert>(13);
    for name in ["I", "J", "K", "L", "M"] {
        go_down(&app, name).await?;
    }
    mail.assert_queued_times::<AlertsPaused>(2);

    Ok(())
}

#[laravel::test]
async fn a_flow_that_ran_too_often_in_an_hour_turns_further_events_away(app: Application) -> laravel::Result<()> {
    let queue = queue::fake().only::<SendAlert>();
    let mail = mail::fake();
    User::factory().create().await?;
    let flow = alerting_flow((None, Some(2))).await?;
    install_limit(None).await?;
    channel("Ops", None).await?;

    go_down(&app, "API").await?;
    go_down(&app, "Shop").await?;
    queue.assert_pushed_times::<SendAlert>(4);
    mail.assert_queued_times::<AlertingFailed>(0);

    let turned_away = go_down(&app, "Blog").await?;
    go_down(&app, "Worker").await?;

    queue.assert_pushed_times::<SendAlert>(4);
    // Each outage that was turned away is held once for its channel, although the flow alerts it twice.
    app.assert_database_count("alert_deliveries", 6).await;
    assert_eq!(held(HoldReason::FlowLimit).await?, 2);
    let run = FlowRun::query()
        .filter(FlowRun::monitor_id.eq(turned_away.id))
        .first_or_fail()
        .await?;
    assert_eq!(run.flow_id, flow.id);
    assert_eq!(run.status, RunStatus::Cancelled);
    assert_eq!(run.reason.as_deref(), Some("flow_limit"));
    assert!(run.finished_at.is_some());
    assert!(run.workflow_run_id.is_none());
    app.assert_database_count("flow_run_steps", 6).await;

    // Nobody heard of those two outages, which the admins are told once rather than per outage.
    mail.assert_queued_times::<AlertingFailed>(1);
    mail.assert_queued_where::<AlertingFailed>(|sent| sent.subject() == "Nobody was alerted that Blog is down");

    // The runs that were turned away do not count as runs, so the flow is back an hour later.
    app.travel(61.minutes());
    go_down(&app, "Cron").await?;
    queue.assert_pushed_times::<SendAlert>(6);

    Ok(())
}

#[laravel::test]
async fn another_flow_that_still_runs_keeps_a_turned_away_event_from_being_silent(
    app: Application,
) -> laravel::Result<()> {
    let _queue = queue::fake().only::<SendAlert>();
    let mail = mail::fake();
    User::factory().create().await?;
    alerting_flow((None, Some(1))).await?;
    install_limit(None).await?;
    channel("Ops", None).await?;

    let mut chain = Chain::default();
    chain.add("trigger", NodeKind::MonitorDown, None);
    chain.add(
        "notify",
        NodeKind::Notify,
        Some(json!({ "targets": { "kind": "monitor_channels" }, "message": null })),
    );
    let mut other = flows::create(NewFlow {
        name: "Also alerts".into(),
        graph: chain.into_graph(),
        origin: FlowOrigin::Custom,
        template_key: None,
        created_by: None,
    })
    .await?;
    assert!(flows::publish(&mut other, None).await?.is_ok());

    go_down(&app, "API").await?;
    go_down(&app, "Shop").await?;

    assert_eq!(
        FlowRun::query()
            .filter(FlowRun::reason.eq("flow_limit"))
            .count()
            .await?,
        1
    );
    mail.assert_queued_times::<AlertingFailed>(0);

    Ok(())
}

#[laravel::test]
async fn a_test_run_shows_what_the_limits_would_hold_without_recording_it(app: Application) -> laravel::Result<()> {
    let queue = queue::fake().only::<SendAlert>();
    let admin = User::factory().create().await?;
    let flow = alerting_flow((None, None)).await?;
    install_limit(None).await?;
    channel("Ops", None).await?;
    channel("Pager", Some((1, 600))).await?;
    // Channels made within the same millisecond have ids in either order, and alerts follow the ids.
    let in_order = NotificationChannel::query()
        .order_by(NotificationChannel::id.asc())
        .pluck(NotificationChannel::name)
        .await?;
    create!(Monitor::factory() { name: "API" }).await?;
    let edit = format!("/automations/{}/edit", flow.id);

    app.post(format!("/automations/{}/test-runs", flow.id))
        .acting_as(&admin)
        .from(&edit)
        .json(json!({ "event_id": null, "event_type": "trigger.monitor_down", "decisions": {} }))
        .follow_redirects()
        .await
        .assert_inertia()
        .equals("test_run.run.status", "completed")
        .equals("test_run.steps.1.output", json!({ "would_send_to": in_order }))
        // Pager took its one alert in the step before.
        .equals(
            "test_run.steps.2.output",
            json!({ "would_send_to": ["Ops"], "held": ["Pager"], "held_by": "channel_limit" }),
        );

    queue.assert_nothing_pushed();
    app.assert_database_count("alert_deliveries", 0).await;
    app.assert_database_count("alert_summaries", 0).await;

    Ok(())
}

#[laravel::test]
async fn an_alert_is_tried_as_often_as_its_channel_says_and_then_marked_failed(
    app: Application,
) -> laravel::Result<()> {
    let _http = client::fake().with("hooks.example.com/*", 500);
    let patient = create!(NotificationChannel::factory() { retry_attempts: 3_i16 }).await?;
    let hasty = create!(NotificationChannel::factory() { retry_attempts: 1_i16 }).await?;
    let delivery = |channel: &NotificationChannel| {
        create!(AlertDelivery {
            notification_channel_id: Some(channel.id),
            channel_name: channel.name.clone(),
            channel_kind: channel.kind,
            event: "monitor.down",
            kind: DeliveryKind::Alert,
            status: DeliveryStatus::Queued,
            created_at: laravel::now(),
        })
    };
    let first = delivery(&patient).await?;
    let second = delivery(&hasty).await?;
    let job = |channel: &NotificationChannel, delivery: &AlertDelivery| SendAlert {
        channel_id: channel.id,
        alert: Alert::test(),
        delivery_id: Some(delivery.id),
    };

    // Failing before the last attempt leaves the job to be retried, and the delivery still queued.
    app.job(job(&patient, &first)).attempt(1).await.assert_failed();
    app.job(job(&patient, &first)).attempt(2).await.assert_failed();
    assert_eq!(
        AlertDelivery::find_or_fail(first.id).await?.status,
        DeliveryStatus::Queued
    );

    app.job(job(&patient, &first)).attempt(3).await.assert_failed();
    let failed = AlertDelivery::find_or_fail(first.id).await?;
    assert_eq!(failed.status, DeliveryStatus::Failed);
    assert!(failed.error.is_some_and(|error| error.contains("500")));

    app.job(job(&hasty, &second)).attempt(1).await.assert_failed();
    assert_eq!(
        AlertDelivery::find_or_fail(second.id).await?.status,
        DeliveryStatus::Failed
    );

    Ok(())
}

#[laravel::test]
async fn a_queued_alert_is_marked_sent_once_its_channel_takes_it(app: Application) -> laravel::Result<()> {
    let _http = client::fake();
    let channel = NotificationChannel::factory().create().await?;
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

    app.job(SendAlert {
        channel_id: channel.id,
        alert: Alert::test(),
        delivery_id: Some(delivery.id),
    })
    .await
    .assert_succeeded();

    assert_eq!(
        AlertDelivery::find_or_fail(delivery.id).await?.status,
        DeliveryStatus::Sent
    );

    Ok(())
}

#[laravel::test]
async fn queued_alerts_count_towards_the_limits(app: Application) -> laravel::Result<()> {
    let queue = queue::fake().only::<SendAlert>();
    alerting_flow((None, None)).await?;
    install_limit(None).await?;
    let ops = channel("Ops", Some((2, 600))).await?;
    for _ in 0..2 {
        create!(AlertDelivery {
            notification_channel_id: Some(ops.id),
            channel_name: ops.name.clone(),
            channel_kind: ops.kind,
            event: "monitor.down",
            kind: DeliveryKind::Alert,
            status: DeliveryStatus::Queued,
            created_at: laravel::now(),
        })
        .await?;
    }

    go_down(&app, "API").await?;

    // The two still waiting in the queue fill the channel's window as much as two sent ones would.
    queue.assert_pushed_times::<SendAlert>(0);
    assert_eq!(held(HoldReason::ChannelLimit).await?, 2);

    Ok(())
}

#[laravel::test]
async fn an_alert_to_a_channel_turned_off_meanwhile_is_not_recorded_as_sent(app: Application) -> laravel::Result<()> {
    let http = client::fake();
    let mut channel = NotificationChannel::factory().create().await?;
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
    update!(channel { enabled: false }).await?;

    app.job(SendAlert {
        channel_id: channel.id,
        alert: Alert::test(),
        delivery_id: Some(delivery.id),
    })
    .await
    .assert_succeeded();

    http.assert_nothing_sent();
    let delivery = AlertDelivery::find_or_fail(delivery.id).await?;
    assert_eq!(delivery.status, DeliveryStatus::Failed);
    assert!(delivery.error.is_some_and(|error| error.contains("turned off")));

    Ok(())
}

#[laravel::test]
async fn a_run_that_has_used_up_its_alerts_says_so_once_and_stops_reminding(app: Application) -> laravel::Result<()> {
    let queue = queue::fake().only::<SendAlert>();
    Flow::query().delete().await?;
    let mut chain = Chain::default();
    chain.add("trigger", NodeKind::MonitorDown, None);
    chain.add(
        "notify",
        NodeKind::Notify,
        Some(json!({ "targets": { "kind": "monitor_channels" }, "message": null })),
    );
    chain.add(
        "remind",
        NodeKind::Remind,
        Some(json!({
            "targets": { "kind": "monitor_channels" },
            "interval_seconds": 600,
            "max_times": null,
            "message": null,
        })),
    );
    let mut flow = flows::create(NewFlow {
        name: "Remind".into(),
        graph: chain.into_graph(),
        origin: FlowOrigin::Custom,
        template_key: None,
        created_by: None,
    })
    .await?;
    assert!(flows::publish(&mut flow, None).await?.is_ok(), "the graph has issues");
    update!(flow {
        max_alerts_per_run: Some(2)
    })
    .await?;
    install_limit(None).await?;
    channel("Ops", None).await?;

    let monitor = create!(Monitor::factory() { name: "API", status: MonitorStatus::Down }).await?;
    let incident = create!(Incident {
        monitor: &monitor,
        cause: "Unexpected status 503",
        started_at: laravel::now(),
    })
    .await?;
    let event = events::store(EventType::MonitorDown, &monitor, Some(&incident)).await?;
    let run = matching::open_run(&event, flow.id, flow.published_version_id.expect("a published flow"))
        .await?
        .expect("a new run");
    let workflow = app
        .workflow(RunFlow { flow_run_id: run.id })
        .claim(runtime::token(run.id, "remind"))
        .await;

    // The alert and one reminder go out; in place of the second the channel is told it was the last.
    for _ in 0..6 {
        app.travel(10.minutes());
        workflow.advance().await;
        limits::send_due_summaries().await?;
    }

    assert_eq!(FlowRun::find_or_fail(run.id).await?.status, RunStatus::Completed);
    queue.assert_pushed_times::<SendAlert>(3);
    queue.assert_pushed_where::<SendAlert>(|job| {
        job.alert.event == "monitor.reminders_stopped"
            && job.alert.title == "No more reminders for API"
            && job.alert.body
                == "This automation reached its limit of 2 alerts per run. You'll still hear when it recovers."
    });
    assert_eq!(
        AlertDelivery::query()
            .filter(
                AlertDelivery::kind.eq(DeliveryKind::LastReminder) & AlertDelivery::status.eq(DeliveryStatus::Queued)
            )
            .count()
            .await?,
        1
    );
    assert_eq!(held(HoldReason::FlowLimit).await?, 0);
    assert!(summaries(&queue).is_empty());
    let done = app::models::FlowRunStep::query()
        .filter(app::models::FlowRunStep::handle.eq("done"))
        .first_or_fail()
        .await?;
    assert_eq!(done.output, Some(json!({ "times": 1 })));

    Ok(())
}

#[laravel::test]
async fn a_reminder_still_being_retried_when_its_incident_resolves_is_dropped(app: Application) -> laravel::Result<()> {
    let http = client::fake();
    let channel = NotificationChannel::factory().create().await?;
    let monitor = Monitor::factory().create().await?;
    let incident = create!(Incident {
        monitor: &monitor,
        cause: "Unexpected status 503",
        started_at: laravel::now().timestamp().minus(10.minutes()),
        resolved_at: laravel::now().timestamp(),
    })
    .await?;
    // Either would say the opposite of what is true once it arrives after "up again".
    for (kind, event) in [
        (DeliveryKind::Reminder, "monitor.still_down"),
        (DeliveryKind::LastReminder, "monitor.reminders_stopped"),
    ] {
        let delivery = create!(AlertDelivery {
            notification_channel_id: Some(channel.id),
            channel_name: channel.name.clone(),
            channel_kind: channel.kind,
            event: "monitor.down",
            incident_id: incident.id,
            kind,
            status: DeliveryStatus::Queued,
            created_at: laravel::now(),
        })
        .await?;
        let alert = Alert {
            event: event.into(),
            incident_id: Some(incident.id),
            ..Alert::test()
        };

        app.job(SendAlert {
            channel_id: channel.id,
            alert,
            delivery_id: Some(delivery.id),
        })
        .attempt(2)
        .await
        .assert_succeeded();

        assert!(AlertDelivery::find(delivery.id).await?.is_none());
    }

    http.assert_sent_count(0);

    Ok(())
}

#[laravel::test]
async fn a_recovery_reaches_whoever_heard_of_the_outage_past_the_channel_and_run_limits(
    app: Application,
) -> laravel::Result<()> {
    let queue = queue::fake().only::<SendAlert>();
    Flow::query().delete().await?;
    let mut chain = Chain::default();
    chain.add("trigger", NodeKind::MonitorDown, None);
    chain.add(
        "notify",
        NodeKind::Notify,
        Some(json!({ "targets": { "kind": "monitor_channels" }, "message": null })),
    );
    chain.add(
        "wait",
        NodeKind::WaitForResolve,
        Some(json!({ "timeout_seconds": 900 })),
    );
    chain.branch("resolved");
    chain.add("recovered", NodeKind::NotifyAlerted, None);
    let mut flow = flows::create(NewFlow {
        name: "Down and up".into(),
        graph: chain.into_graph(),
        origin: FlowOrigin::Custom,
        template_key: None,
        created_by: None,
    })
    .await?;
    assert!(flows::publish(&mut flow, None).await?.is_ok(), "the graph has issues");
    update!(flow {
        max_alerts_per_run: Some(2)
    })
    .await?;
    install_limit(None).await?;
    channel("Ops", Some((1, 600))).await?;
    channel("Pager", None).await?;
    let recover = async |monitor: &Monitor| -> laravel::Result<()> {
        let mut incident = monitor.incidents().first_or_fail().await?;
        update!(incident {
            resolved_at: laravel::now()
        })
        .await?;

        matching::settle(incident.id).await
    };

    // The two down alerts use up the run's alerts and what Ops takes in ten minutes.
    let api = go_down(&app, "API").await?;
    recover(&api).await?;

    let recoveries = |queue: &queue::QueueFake| {
        queue
            .pushed::<SendAlert>()
            .iter()
            .filter(|job| job.alert.event == "monitor.up")
            .count()
    };
    assert_eq!(recoveries(&queue), 2);
    app.assert_database_count("alert_summaries", 0).await;

    // The installation's limit is the one a recovery waits behind like any other alert.
    app.travel(11.minutes());
    install_limit(Some(6)).await?;
    let shop = go_down(&app, "Shop").await?;
    recover(&shop).await?;

    assert_eq!(recoveries(&queue), 2);
    assert_eq!(held(HoldReason::GlobalLimit).await?, 2);

    Ok(())
}

#[laravel::test]
async fn a_recovery_flow_out_of_runs_still_tells_whoever_heard_of_the_outage(app: Application) -> laravel::Result<()> {
    let queue = queue::fake().only::<SendAlert>();
    let _mail = mail::fake();
    for (name, max) in [("Down alerts", 2), ("Recovery alerts", 1)] {
        let mut flow = Flow::query().filter(Flow::name.eq(name)).first_or_fail().await?;
        update!(flow {
            max_runs_per_hour: Some(max)
        })
        .await?;
    }
    install_limit(None).await?;
    channel("Ops", None).await?;

    // The third outage is turned away, so nobody heard of it.
    let mut monitors = Vec::new();
    for name in ["API", "Shop", "Blog"] {
        monitors.push(go_down(&app, name).await?);
    }
    for monitor in &monitors {
        let mut incident = monitor.incidents().first_or_fail().await?;
        update!(incident {
            resolved_at: laravel::now()
        })
        .await?;
        let event = events::store(EventType::MonitorUp, monitor, Some(&incident)).await?;
        app.job(MatchFlows { event_id: event.id }).await.assert_succeeded();
    }

    let titles = |event: &str| -> Vec<String> {
        let mut titles: Vec<String> = queue
            .pushed::<SendAlert>()
            .iter()
            .filter(|job| job.alert.event == event)
            .map(|job| job.alert.title.clone())
            .collect();
        titles.sort();
        titles
    };
    assert_eq!(titles("monitor.down").len(), 2);
    assert_eq!(titles("monitor.up"), ["API is up again", "Shop is up again"]);
    assert_eq!(held(HoldReason::FlowLimit).await?, 2);

    Ok(())
}

async fn queued(channel: &NotificationChannel, backup_for: Option<&AlertDelivery>) -> laravel::Result<AlertDelivery> {
    create!(AlertDelivery {
        notification_channel_id: Some(channel.id),
        channel_name: channel.name.clone(),
        channel_kind: channel.kind,
        event: "monitor.down",
        kind: DeliveryKind::Reminder,
        status: DeliveryStatus::Queued,
        backup_for_id: backup_for.map(|delivery| delivery.id),
        created_at: laravel::now(),
    })
    .await
}

async fn backup_of(delivery: &AlertDelivery) -> laravel::Result<Option<AlertDelivery>> {
    AlertDelivery::query()
        .filter(AlertDelivery::backup_for_id.eq(delivery.id))
        .first()
        .await
}

#[laravel::test]
async fn an_alert_its_channel_gives_up_on_goes_to_the_backup_and_the_admins_hear_once(
    app: Application,
) -> laravel::Result<()> {
    let _http = client::fake().with("hooks.example.com/*", 500);
    let queue = queue::fake().only::<SendAlert>();
    let mail = mail::fake();
    let admin = User::factory().create().await?;
    let backup = channel("Mail", None).await?;
    let slack = create!(NotificationChannel::factory() {
        name: "Slack",
        retry_attempts: 2_i16,
        backup_channel_id: Some(backup.id),
    })
    .await?;
    let first = queued(&slack, None).await?;
    let job = |delivery: &AlertDelivery| SendAlert {
        channel_id: slack.id,
        alert: Alert::test(),
        delivery_id: Some(delivery.id),
    };

    // Only once every attempt failed does the backup get it.
    app.job(job(&first)).attempt(1).await.assert_failed();
    assert!(backup_of(&first).await?.is_none());

    app.job(job(&first)).attempt(2).await.assert_failed();
    assert_eq!(
        AlertDelivery::find_or_fail(first.id).await?.status,
        DeliveryStatus::Failed
    );
    let passed_on = backup_of(&first).await?.expect("a delivery to the backup");
    assert_eq!(passed_on.notification_channel_id, Some(backup.id));
    assert_eq!(passed_on.status, DeliveryStatus::Queued);
    assert_eq!(passed_on.kind, DeliveryKind::Reminder);
    queue.assert_pushed_times::<SendAlert>(1);
    queue.assert_pushed_where::<SendAlert>(|job| {
        job.channel_id == backup.id && job.delivery_id == Some(passed_on.id) && job.alert.title == Alert::test().title
    });
    let entry = LogEntry::query()
        .filter(LogEntry::event.eq("alert.passed_to_backup"))
        .first_or_fail()
        .await?;
    assert_eq!(entry.subject_id, Some(slack.id));
    assert_eq!(entry.context["backup"], "Mail");
    mail.assert_queued_times::<ChannelFailed>(1);
    mail.assert_queued_where::<ChannelFailed>(|sent| {
        sent.has_to(&admin.email)
            && sent.subject() == "Slack could not deliver an alert"
            && sent
                .text()
                .is_some_and(|text| text.contains("500") && text.contains("The alert went to Mail instead."))
    });

    // A second failure within the hour is passed on as well, without another email.
    let second = queued(&slack, None).await?;
    app.job(job(&second)).attempt(2).await.assert_failed();
    assert!(backup_of(&second).await?.is_some());
    queue.assert_pushed_times::<SendAlert>(2);
    mail.assert_queued_times::<ChannelFailed>(1);

    Ok(())
}

#[laravel::test]
async fn an_alert_that_was_already_a_backup_goes_no_further(app: Application) -> laravel::Result<()> {
    let _http = client::fake().with("hooks.example.com/*", 500);
    let queue = queue::fake().only::<SendAlert>();
    let mail = mail::fake();
    User::factory().create().await?;
    let pager = channel("Pager", None).await?;
    let mail_channel = create!(NotificationChannel::factory() {
        name: "Mail",
        retry_attempts: 1_i16,
        backup_channel_id: Some(pager.id),
    })
    .await?;
    let slack = channel("Slack", None).await?;
    let original = queued(&slack, None).await?;
    let passed_on = queued(&mail_channel, Some(&original)).await?;

    app.job(SendAlert {
        channel_id: mail_channel.id,
        alert: Alert::test(),
        delivery_id: Some(passed_on.id),
    })
    .await
    .assert_failed();

    assert_eq!(
        AlertDelivery::find_or_fail(passed_on.id).await?.status,
        DeliveryStatus::Failed
    );
    assert!(backup_of(&passed_on).await?.is_none());
    queue.assert_nothing_pushed();
    mail.assert_queued_where::<ChannelFailed>(|sent| {
        sent.text()
            .is_some_and(|text| text.contains("already a backup for another channel"))
    });

    Ok(())
}

#[laravel::test]
async fn an_alert_passed_to_a_backup_is_held_by_the_backups_limit(app: Application) -> laravel::Result<()> {
    let _http = client::fake().with("hooks.example.com/*", 500);
    let queue = queue::fake().only::<SendAlert>();
    let mail = mail::fake();
    User::factory().create().await?;
    install_limit(None).await?;
    let backup = channel("Mail", Some((1, 600))).await?;
    queued(&backup, None).await?;
    let slack = create!(NotificationChannel::factory() {
        name: "Slack",
        retry_attempts: 1_i16,
        backup_channel_id: Some(backup.id),
    })
    .await?;
    let failed = queued(&slack, None).await?;

    app.job(SendAlert {
        channel_id: slack.id,
        alert: Alert::test(),
        delivery_id: Some(failed.id),
    })
    .await
    .assert_failed();

    let passed_on = backup_of(&failed).await?.expect("a delivery to the backup");
    assert_eq!(passed_on.status, DeliveryStatus::Held);
    assert_eq!(passed_on.held_by, Some(HoldReason::ChannelLimit));
    queue.assert_nothing_pushed();
    app.assert_database_count("alert_summaries", 1).await;
    mail.assert_queued_where::<ChannelFailed>(|sent| {
        sent.text()
            .is_some_and(|text| text.contains("whose limit held it back"))
    });

    Ok(())
}

#[laravel::test]
async fn an_alert_whose_channel_has_no_backup_says_so_to_the_admins(app: Application) -> laravel::Result<()> {
    let _http = client::fake().with("hooks.example.com/*", 500);
    let mail = mail::fake();
    User::factory().create().await?;
    let slack = create!(NotificationChannel::factory() { name: "Slack", retry_attempts: 1_i16 }).await?;
    let failed = queued(&slack, None).await?;

    app.job(SendAlert {
        channel_id: slack.id,
        alert: Alert::test(),
        delivery_id: Some(failed.id),
    })
    .await
    .assert_failed();

    assert!(backup_of(&failed).await?.is_none());
    mail.assert_queued_where::<ChannelFailed>(|sent| {
        sent.text()
            .is_some_and(|text| text.contains("there is no backup channel"))
    });

    Ok(())
}

/// A flow with these nodes after its trigger, that may start so many runs an hour.
async fn flow_of(nodes: Vec<(&str, NodeKind, Option<Value>)>, max_runs_per_hour: i32) -> laravel::Result<Flow> {
    Flow::query().delete().await?;

    let mut chain = Chain::default();
    for (id, kind, config) in nodes {
        chain.add(id, kind, config);
    }
    let mut flow = flows::create(NewFlow {
        name: "Down alerts".into(),
        graph: chain.into_graph(),
        origin: FlowOrigin::Custom,
        template_key: None,
        created_by: None,
    })
    .await?;
    let issues = flows::publish(&mut flow, None).await?;
    assert!(issues.is_ok(), "the graph has issues");
    update!(flow {
        max_runs_per_hour: Some(max_runs_per_hour)
    })
    .await?;

    Ok(flow)
}

fn to_monitor_channels() -> Option<Value> {
    Some(json!({ "targets": { "kind": "monitor_channels" }, "message": null }))
}

async fn resolve(monitor: &Monitor) -> laravel::Result<()> {
    update!(Incident::query().filter(Incident::monitor_id.eq(monitor.id)) {
        resolved_at: laravel::now()
    })
    .await?;

    Ok(())
}

#[laravel::test]
async fn an_outage_of_300_monitors_leaves_none_unaccounted_for(app: Application) -> laravel::Result<()> {
    let queue = queue::fake().only::<SendAlert>();
    let _mail = mail::fake();
    flow_of(
        vec![
            ("trigger", NodeKind::MonitorDown, None),
            ("notify", NodeKind::Notify, to_monitor_channels()),
        ],
        200,
    )
    .await?;
    // The limits a new installation has: 300 alerts an hour in all and 30 per ten minutes on a channel.
    let channels = [channel("Ops", Some((30, 600))).await?, channel("Pager", None).await?];
    let mut incidents = Vec::new();

    for number in 0..300 {
        let monitor = go_down(&app, &format!("Site {number}")).await?;
        incidents.extend(
            Incident::query()
                .filter(Incident::monitor_id.eq(monitor.id))
                .pluck(Incident::id)
                .await?,
        );
    }
    assert_eq!(
        FlowRun::query()
            .filter(FlowRun::reason.eq("flow_limit"))
            .count()
            .await?,
        100
    );

    app.travel(10.minutes());
    limits::send_due_summaries().await?;
    app.travel(51.minutes());
    limits::send_due_summaries().await?;

    for channel in channels {
        let deliveries = AlertDelivery::query()
            .filter(AlertDelivery::notification_channel_id.eq(channel.id))
            .filter(AlertDelivery::kind.eq(DeliveryKind::Alert))
            .get()
            .await?;
        for incident in &incidents {
            let about = deliveries
                .iter()
                .filter(|delivery| delivery.incident_id == Some(*incident));
            assert_eq!(about.count(), 1, "{} hears of every outage once", channel.name);
        }

        let jobs = queue.pushed::<SendAlert>();
        let to_channel: Vec<_> = jobs.iter().filter(|job| job.channel_id == channel.id).collect();
        let alerts = to_channel
            .iter()
            .filter(|job| job.alert.event == "monitor.down")
            .count();
        let summed_up: usize = to_channel
            .iter()
            .filter(|job| job.alert.event == "alerts.held")
            .map(|job| job.alert.title.split(' ').next().unwrap().parse::<usize>().unwrap())
            .sum();
        assert!(alerts > 0 && summed_up > 0);
        assert_eq!(
            alerts + summed_up,
            300,
            "{}: {alerts} alerts and {summed_up} in summaries",
            channel.name
        );
    }

    Ok(())
}

#[laravel::test]
async fn the_summary_says_which_outages_that_were_turned_away_still_last(app: Application) -> laravel::Result<()> {
    let queue = queue::fake().only::<SendAlert>();
    let _mail = mail::fake();
    flow_of(
        vec![
            ("trigger", NodeKind::MonitorDown, None),
            ("notify", NodeKind::Notify, to_monitor_channels()),
        ],
        1,
    )
    .await?;
    install_limit(None).await?;
    channel("Ops", None).await?;

    go_down(&app, "API").await?;
    let blog = go_down(&app, "Blog").await?;
    go_down(&app, "Shop").await?;
    resolve(&blog).await?;

    app.travel(10.minutes());
    limits::send_due_summaries().await?;

    let sent = summaries(&queue);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].title, "2 alerts were held back");
    assert!(
        sent[0]
            .body
            .contains("They were about: Shop, Blog. 1 of 2 outages are not over yet."),
        "{}",
        sent[0].body
    );

    Ok(())
}

#[laravel::test]
async fn a_turned_away_event_is_held_only_for_the_channels_its_flow_would_have_alerted(
    app: Application,
) -> laravel::Result<()> {
    let _queue = queue::fake().only::<SendAlert>();
    let _mail = mail::fake();
    let ops = channel("Ops", None).await?;
    let boss = channel("Boss", None).await?;
    channel("Marketing", None).await?;
    let to = |channel: &NotificationChannel| {
        Some(json!({ "targets": { "kind": "channels", "channel_ids": [channel.id] }, "message": null }))
    };
    // Ops only hears of web sites, and the boss of those that stay down.
    flow_of(
        vec![
            ("trigger", NodeKind::MonitorDown, None),
            (
                "web",
                NodeKind::Condition,
                Some(json!({
                    "match": "all",
                    "rules": [
                        { "field": "monitor_kind", "operator": "in", "value": ["http"] },
                        { "field": "down_for_seconds", "operator": "lte", "value": 60 },
                    ],
                })),
            ),
            ("ops", NodeKind::Notify, to(&ops)),
            (
                "wait",
                NodeKind::WaitForResolve,
                Some(json!({ "timeout_seconds": 600 })),
            ),
            ("boss", NodeKind::Notify, to(&boss)),
        ],
        0,
    )
    .await?;

    go_down(&app, "Shop").await?;
    let held_for = AlertDelivery::query()
        .order_by(AlertDelivery::channel_name.asc())
        .pluck(AlertDelivery::channel_name)
        .await?;
    assert_eq!(held_for, ["Boss", "Ops"]);

    // The flow's condition keeps this one from everybody.
    let monitor = create!(Monitor::factory().push() { status: MonitorStatus::Down }).await?;
    let event = events::store(EventType::MonitorDown, &monitor, None).await?;
    app.job(MatchFlows { event_id: event.id }).await.assert_succeeded();
    app.assert_database_count("alert_deliveries", 2).await;

    // This one was over before anyone looked, which a run would not have alerted about either. Matching it again
    // changes nothing.
    let monitor = create!(Monitor::factory() { status: MonitorStatus::Up }).await?;
    let incident = create!(Incident {
        monitor: &monitor,
        cause: "Unexpected status 503",
        started_at: laravel::now(),
        resolved_at: laravel::now(),
    })
    .await?;
    let event = events::store(EventType::MonitorDown, &monitor, Some(&incident)).await?;
    app.job(MatchFlows { event_id: event.id }).await.assert_succeeded();
    app.job(MatchFlows { event_id: event.id }).await.assert_succeeded();
    app.assert_database_count("alert_deliveries", 2).await;

    Ok(())
}

#[laravel::test]
async fn an_alert_held_before_the_one_that_opened_the_summary_is_counted_in_it(
    app: Application,
) -> laravel::Result<()> {
    let queue = queue::fake().only::<SendAlert>();
    let ops = channel("Ops", None).await?;
    let mut limits = limits::Limits::outside_a_run().await?;
    let hold = async |created_at: Timestamp| {
        create!(AlertDelivery {
            notification_channel_id: Some(ops.id),
            channel_name: ops.name.clone(),
            channel_kind: ops.kind,
            event: "monitor.down",
            kind: DeliveryKind::Alert,
            status: DeliveryStatus::Held,
            held_by: Some(HoldReason::FlowLimit),
            created_at,
        })
        .await
    };
    let now = laravel::now().timestamp();

    // Two workers at once: the later alert gets to the summary first.
    let earlier = hold(now.minus(1.seconds())).await?;
    let later = hold(now).await?;
    limits.held(&later, &ops).await?;
    limits.held(&earlier, &ops).await?;

    app.travel(11.minutes());
    limits::send_due_summaries().await?;
    assert_eq!(summaries(&queue)[0].title, "2 alerts were held back");

    Ok(())
}
