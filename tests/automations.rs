use app::actions::alerts::Alert;
use app::automations::catalog::NodeKind;
use app::automations::events::{self, EventType};
use app::automations::flows::{self, NewFlow};
use app::automations::graph::Graph;
use app::automations::matching;
use app::automations::templates::{Chain, TemplateKey};
use app::jobs::SendAlert;
use app::models::{
    AlertDelivery, Flow, FlowOrigin, FlowRun, FlowTrigger, FlowVersion, Incident, Monitor, MonitorStatus,
    NotificationChannel, RecordedEvent, RunMode, RunStatus, User,
};
use laravel::http::client;
use laravel::model::{create, update};
use laravel::testing::prelude::*;
use laravel::{mail, queue};
use serde_json::Value;

fn alert_the_monitors_channels() -> Graph {
    let mut chain = Chain::default();
    chain.add("trigger", NodeKind::MonitorDown, None);
    chain.add(
        "notify",
        NodeKind::Notify,
        Some(json!({ "targets": { "kind": "monitor_channels" }, "message": null })),
    );

    chain.into_graph()
}

fn alert_channel(channel: &NotificationChannel) -> Graph {
    let mut chain = Chain::default();
    chain.add("trigger", NodeKind::MonitorDown, None);
    chain.add(
        "notify",
        NodeKind::Notify,
        Some(json!({ "targets": { "kind": "channels", "channel_ids": [channel.id] }, "message": null })),
    );

    chain.into_graph()
}

async fn draft_of(name: &str, graph: Graph) -> laravel::Result<Flow> {
    flows::create(NewFlow {
        name: name.into(),
        graph,
        origin: FlowOrigin::Custom,
        template_key: None,
        created_by: None,
    })
    .await
}

async fn published(name: &str, graph: Graph) -> laravel::Result<Flow> {
    let mut flow = draft_of(name, graph).await?;
    assert!(flows::publish(&mut flow, None).await?.is_ok(), "the graph has issues");

    Ok(flow)
}

async fn outage(name: &str) -> laravel::Result<(Monitor, RecordedEvent)> {
    let monitor = create!(Monitor::factory() { name, status: MonitorStatus::Down }).await?;
    let incident = create!(Incident {
        monitor: &monitor,
        cause: "Unexpected status 503",
        started_at: laravel::now(),
    })
    .await?;
    let event = events::store(EventType::MonitorDown, &monitor, Some(&incident)).await?;

    Ok((monitor, event))
}

/// The page a visit renders, read the way the Inertia client receives it.
async fn page(app: &Application, user: &User, url: &str) -> Value {
    let page = app.get(url).acting_as(user).await.assert_inertia();

    serde_json::to_value(page.page()).expect("an Inertia page serializes")
}

#[laravel::test]
async fn automations_are_for_admins(app: Application) -> laravel::Result<()> {
    let viewer = User::factory().viewer().create().await?;
    let flow = draft_of("Escalate", alert_the_monitors_channels()).await?;
    let pages = [
        "/automations".to_owned(),
        "/automations/create".to_owned(),
        "/automations/rules/create".to_owned(),
        format!("/automations/{}/edit", flow.id),
        format!("/automations/{}/runs", flow.id),
    ];

    for url in &pages {
        app.get(url).await.assert_redirect_to("/login");
        app.get(url).acting_as(&viewer).await.assert_status(403);
    }

    app.post("/automations")
        .acting_as(&viewer)
        .json(json!({ "name": "Mine", "template": "blank" }))
        .await
        .assert_status(403);
    app.post(format!("/automations/{}/publication", flow.id))
        .acting_as(&viewer)
        .await
        .assert_status(403);
    app.delete(format!("/automations/{}", flow.id))
        .acting_as(&viewer)
        .await
        .assert_status(403);
    app.assert_database_count("flows", 11).await;

    Ok(())
}

#[laravel::test]
async fn the_overview_lists_automations_and_the_monitors_nobody_hears_about(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    Flow::query().delete().await?;
    let covered = create!(Monitor::factory() { name: "Covered" }).await?;
    let silent = create!(Monitor::factory() { name: "Silent" }).await?;
    create!(Monitor::factory() { name: "Paused", paused: true }).await?;

    let mut chain = Chain::default();
    chain.add(
        "trigger",
        NodeKind::MonitorDown,
        Some(json!({ "scope": { "kind": "monitor", "ids": [covered.id] } })),
    );
    chain.add(
        "notify",
        NodeKind::Notify,
        Some(json!({ "targets": { "kind": "monitor_channels" }, "message": null })),
    );
    let flow = published("Watch the covered one", chain.into_graph()).await?;
    draft_of("Still a draft", TemplateKey::Blank.graph()).await?;

    let (_, event) = {
        let incident = create!(Incident {
            monitor: &covered,
            started_at: laravel::now(),
        })
        .await?;

        (
            (),
            events::store(EventType::MonitorDown, &covered, Some(&incident)).await?,
        )
    };
    matching::open_run(&event, flow.id, flow.published_version_id.expect("published"))
        .await?
        .expect("a run");

    let page = page(&app, &admin, "/automations").await;

    assert_eq!(page["component"], "automations/Index");
    assert_eq!(
        page["props"]["silent_monitors"],
        json!([{ "id": silent.id, "name": "Silent" }])
    );

    let listed = &page["props"]["automations"];
    assert_eq!(listed.as_array().map(Vec::len), Some(2));
    assert_eq!(listed[0]["name"], "Still a draft");
    assert_eq!(listed[0]["enabled"], false);
    assert_eq!(listed[0]["trigger_type"], Value::Null);
    assert_eq!(listed[0]["published_version"], Value::Null);
    assert_eq!(listed[0]["has_unpublished_changes"], true);
    assert_eq!(listed[0]["last_run"], Value::Null);

    assert_eq!(listed[1]["id"], json!(flow.id));
    assert_eq!(listed[1]["enabled"], true);
    assert_eq!(listed[1]["origin"], "custom");
    assert_eq!(listed[1]["trigger_type"], "trigger.monitor_down");
    assert_eq!(listed[1]["scope"], json!({ "kind": "monitor", "ids": [covered.id] }));
    assert_eq!(listed[1]["scope_labels"], json!(["Covered"]));
    assert_eq!(listed[1]["published_version"], 1);
    assert_eq!(listed[1]["has_unpublished_changes"], false);
    assert_eq!(listed[1]["runs_last_7_days"], 1);
    assert_eq!(listed[1]["last_run"]["event_type"], "trigger.monitor_down");
    assert_eq!(listed[1]["last_run"]["status"], "running");
    assert_eq!(listed[1]["last_run"]["flow_version_number"], 1);
    assert_eq!(
        listed[1]["last_run"]["monitor"],
        json!({ "id": covered.id, "name": "Covered" })
    );

    Ok(())
}

#[laravel::test]
async fn an_automation_starts_from_a_template_as_a_draft(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;

    let chooser = page(&app, &admin, "/automations/create").await;
    assert_eq!(chooser["component"], "automations/Create");
    assert_eq!(chooser["props"]["templates"].as_array().map(Vec::len), Some(6));
    assert_eq!(chooser["props"]["catalog"].as_array().map(Vec::len), Some(15));

    app.post("/automations")
        .acting_as(&admin)
        .json(json!({ "name": "", "template": "down_and_up" }))
        .await
        .assert_invalid(&["name"]);

    let response = app
        .post("/automations")
        .acting_as(&admin)
        .json(json!({ "name": "Tell the team", "template": "down_and_up" }))
        .await;
    let flow = Flow::query()
        .filter(Flow::name.eq("Tell the team"))
        .first_or_fail()
        .await?;
    response.assert_redirect_to(format!("/automations/{}/edit", flow.id));

    assert_eq!(flow.origin, FlowOrigin::Template);
    assert_eq!(flow.template_key.as_deref(), Some("down_and_up"));
    assert!(!flow.enabled);
    assert!(flow.published_version_id.is_none());
    assert_eq!(flows::draft(&flow, None).await?.graph, TemplateKey::DownAndUp.graph());

    Ok(())
}

#[laravel::test]
async fn the_editor_gets_the_draft_with_everything_to_edit_it(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let channel = NotificationChannel::factory().create().await?;
    let flow = published("Escalate", alert_the_monitors_channels()).await?;
    outage("API").await?;

    let page = page(&app, &admin, &format!("/automations/{}/edit", flow.id)).await;
    let props = &page["props"];

    assert_eq!(page["component"], "automations/Edit");
    assert_eq!(
        props["automation"],
        json!({
            "id": flow.id,
            "name": "Escalate",
            "description": null,
            "enabled": true,
            "origin": "custom",
            "max_alerts_per_run": 50,
            "max_runs_per_hour": 200,
        })
    );
    assert_eq!(props["draft"]["number"], 2);
    assert_eq!(props["draft"]["stop_on_resolve"], true);
    assert_eq!(props["draft"]["published_at"], Value::Null);
    assert_eq!(props["draft"]["graph"], json!(alert_the_monitors_channels()));
    assert_eq!(props["published"]["number"], 1);
    assert_eq!(props["versions"].as_array().map(Vec::len), Some(1));
    assert_eq!(props["versions"][0]["number"], 1);
    assert_eq!(props["catalog"].as_array().map(Vec::len), Some(15));
    assert_eq!(props["options"]["channels"][0]["id"], json!(channel.id));
    assert_eq!(props["options"]["samples"][0]["type"], "trigger.monitor_down");
    assert_eq!(props["options"]["samples"][0]["variables"]["monitor.name"], "API");
    assert_eq!(props["issues"], json!([]));
    assert_eq!(props["test_run"], Value::Null);
    assert_eq!(props["recent_runs"], json!([]));

    Ok(())
}

#[laravel::test]
async fn saving_keeps_a_draft_with_problems_and_publishing_refuses_it(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let mut flow = published("Escalate", alert_the_monitors_channels()).await?;
    let edit = format!("/automations/{}/edit", flow.id);

    let mut chain = Chain::default();
    chain.add("trigger", NodeKind::MonitorDown, None);
    chain.add(
        "notify",
        NodeKind::Notify,
        Some(json!({ "targets": { "kind": "channels", "channel_ids": [] }, "message": null })),
    );
    let broken = chain.into_graph();

    app.put(format!("/automations/{}", flow.id))
        .acting_as(&admin)
        .from(&edit)
        .json(json!({
            "name": "Escalate faster",
            "description": "Pages whoever is on call.",
            "stop_on_resolve": false,
            "graph": broken,
        }))
        .follow_redirects()
        .await
        .assert_inertia()
        .missing_flash("toast")
        .equals("issues.0.code", "missing_targets");

    flow = Flow::find_or_fail(flow.id).await?;
    assert_eq!(flow.name, "Escalate faster");
    assert_eq!(flow.description.as_deref(), Some("Pages whoever is on call."));
    let draft = flows::draft(&flow, None).await?;
    assert!(!draft.stop_on_resolve);
    assert_eq!(draft.graph, broken);

    let page = page(&app, &admin, &edit).await;
    assert_eq!(
        page["props"]["issues"],
        json!([{ "node_id": "notify", "edge_id": null, "code": "missing_targets", "params": {} }])
    );

    app.post(format!("/automations/{}/publication", flow.id))
        .acting_as(&admin)
        .from(&edit)
        .await
        .assert_redirect_to(&edit)
        .assert_invalid(&["graph"]);

    // What runs is still what was published before.
    let live = flows::published(&Flow::find_or_fail(flow.id).await?)
        .await?
        .expect("a published version");
    assert_eq!(live.number, 1);
    assert_eq!(live.graph, alert_the_monitors_channels());

    app.put(format!("/automations/{}", flow.id))
        .acting_as(&admin)
        .json(json!({ "name": "", "description": null, "stop_on_resolve": true, "graph": broken }))
        .await
        .assert_invalid(&["name"]);

    Ok(())
}

#[laravel::test]
async fn publishing_makes_the_draft_live_and_turns_a_new_automation_on(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    Flow::query().delete().await?;
    let flow = draft_of("Escalate", alert_the_monitors_channels()).await?;

    app.post(format!("/automations/{}/activation", flow.id))
        .acting_as(&admin)
        .await
        .assert_invalid(&["enabled"]);

    app.post(format!("/automations/{}/publication", flow.id))
        .acting_as(&admin)
        .from(&format!("/automations/{}/edit", flow.id))
        .follow_redirects()
        .await
        .assert_inertia()
        .flash("toast.key", "automation_published")
        .flash("toast.name", "Escalate")
        .equals("automation.enabled", true)
        .equals("published.number", 1);
    app.assert_database_has(
        "log_entries",
        json!({
            "event": "automation.published",
            "actor_id": admin.id,
            "subject_kind": "automation",
            "subject_id": flow.id,
            "subject_name": "Escalate",
        }),
    )
    .await;

    let flow = Flow::find_or_fail(flow.id).await?;
    let version = flows::published(&flow).await?.expect("a published version");
    assert!(flow.enabled);
    assert_eq!(version.published_by, Some(admin.id));
    assert_eq!(
        FlowTrigger::query()
            .filter(FlowTrigger::flow_id.eq(flow.id))
            .count()
            .await?,
        1
    );

    // Nothing changed since, so there is nothing to publish again.
    app.post(format!("/automations/{}/publication", flow.id))
        .acting_as(&admin)
        .await
        .assert_invalid(&["graph"]);
    assert_eq!(
        FlowVersion::query()
            .filter(FlowVersion::published_at.is_not_null())
            .count()
            .await?,
        1
    );

    Ok(())
}

#[laravel::test]
async fn turning_an_automation_off_stops_it_and_its_runs(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    Flow::query().delete().await?;
    let mut chain = Chain::default();
    chain.add("trigger", NodeKind::MonitorDown, None);
    chain.add("delay", NodeKind::Delay, Some(json!({ "seconds": 600 })));
    chain.add(
        "notify",
        NodeKind::Notify,
        Some(json!({ "targets": { "kind": "monitor_channels" }, "message": null })),
    );
    let flow = published("Wait, then alert", chain.into_graph()).await?;
    let queue = queue::fake().only::<SendAlert>();
    NotificationChannel::factory().create().await?;
    let (_, event) = outage("API").await?;
    matching::match_flows(&event).await?;
    let run = FlowRun::query().first_or_fail().await?;
    assert_eq!(run.status, RunStatus::Waiting);

    app.delete(format!("/automations/{}/activation", flow.id))
        .acting_as(&admin)
        .await
        .assert_redirect();

    assert!(!Flow::find_or_fail(flow.id).await?.enabled);
    app.assert_database_count("flow_triggers", 0).await;
    let run = FlowRun::find_or_fail(run.id).await?;
    assert_eq!(run.status, RunStatus::Cancelled);
    assert_eq!(run.reason.as_deref(), Some("disabled"));

    app.travel(1.hours());
    app.command("workflow:recover").await.assert_successful();
    queue.assert_nothing_pushed();

    app.post(format!("/automations/{}/activation", flow.id))
        .acting_as(&admin)
        .await
        .assert_redirect();
    assert!(Flow::find_or_fail(flow.id).await?.enabled);
    app.assert_database_count("flow_triggers", 1).await;

    Ok(())
}

#[laravel::test]
async fn archiving_takes_an_automation_out_of_use_and_out_of_sight(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let flow = published("Escalate", alert_the_monitors_channels()).await?;

    app.delete(format!("/automations/{}", flow.id))
        .acting_as(&admin)
        .await
        .assert_redirect_to("/automations");

    let archived = Flow::find_or_fail(flow.id).await?;
    assert!(archived.archived_at.is_some());
    assert!(!archived.enabled);
    assert_eq!(
        FlowTrigger::query()
            .filter(FlowTrigger::flow_id.eq(flow.id))
            .count()
            .await?,
        0
    );

    let page = page(&app, &admin, "/automations").await;
    assert_eq!(page["props"]["automations"].as_array().map(Vec::len), Some(10));

    app.get(format!("/automations/{}/edit", flow.id))
        .acting_as(&admin)
        .await
        .assert_status(404);
    app.post(format!("/automations/{}/activation", flow.id))
        .acting_as(&admin)
        .await
        .assert_status(404);

    Ok(())
}

#[laravel::test]
async fn a_test_run_shows_where_the_draft_would_send_without_sending(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let queue = queue::fake().only::<SendAlert>();
    let channel = create!(NotificationChannel::factory() { name: "Ops" }).await?;
    let mut chain = Chain::default();
    chain.add("trigger", NodeKind::MonitorDown, None);
    chain.add(
        "wait",
        NodeKind::WaitForResolve,
        Some(json!({ "timeout_seconds": 600 })),
    );
    chain.branch("resolved");
    chain.add(
        "notify",
        NodeKind::Notify,
        Some(json!({ "targets": { "kind": "channels", "channel_ids": [channel.id] }, "message": null })),
    );
    let flow = draft_of("Escalate", chain.into_graph()).await?;
    let edit = format!("/automations/{}/edit", flow.id);
    let test_runs = format!("/automations/{}/test-runs", flow.id);

    // Nothing to try it on yet.
    app.post(&test_runs)
        .acting_as(&admin)
        .json(json!({ "event_id": null, "event_type": "trigger.monitor_down", "decisions": {} }))
        .await
        .assert_invalid(&["event_id"]);
    app.post(&test_runs)
        .acting_as(&admin)
        .json(json!({ "event_id": null, "event_type": "trigger.monitor_up", "decisions": {} }))
        .await
        .assert_invalid(&["event_type"]);

    let (monitor, event) = outage("API").await?;

    let response = app
        .post(&test_runs)
        .acting_as(&admin)
        .from(&edit)
        .json(json!({
            "event_id": event.id,
            "event_type": "trigger.monitor_down",
            "decisions": { "wait": "resolved" },
        }))
        .follow_redirects()
        .await;
    let page = response.assert_inertia();

    let run = FlowRun::query().first_or_fail().await?;
    assert_eq!(run.mode, RunMode::Test);
    page.equals("test_run.run.id", json!(run.id))
        .equals("test_run.run.mode", "test")
        .equals("test_run.run.status", "completed")
        .equals("test_run.run.event_type", "trigger.monitor_down")
        .equals("test_run.run.monitor", json!({ "id": monitor.id, "name": "API" }))
        .has_count("test_run.steps", 3)
        .equals("test_run.steps.0.node_id", "trigger")
        .equals("test_run.steps.0.output.monitor", "API")
        .equals("test_run.steps.1.handle", "resolved")
        .equals("test_run.steps.1.output.outcome", "resolved")
        .equals("test_run.steps.2.status", "succeeded")
        .equals("test_run.steps.2.output", json!({ "would_send_to": ["Ops"] }))
        .equals("recent_runs", json!([]));
    queue.assert_nothing_pushed();
    app.assert_database_count("alert_deliveries", 0).await;

    // The trace shows once.
    page.reload().await.equals("test_run", Value::Null);

    // Without a recent event, one is made up for a monitor.
    app.post(&test_runs)
        .acting_as(&admin)
        .from(&edit)
        .json(json!({ "event_id": null, "event_type": "trigger.monitor_down", "decisions": {} }))
        .follow_redirects()
        .await
        .assert_inertia()
        .equals("test_run.run.monitor.name", "API")
        .equals("test_run.steps.1.handle", "timeout")
        .has_count("test_run.steps", 2)
        .has_count("options.samples", 1);
    queue.assert_nothing_pushed();

    Ok(())
}

#[laravel::test]
async fn an_earlier_version_can_be_put_back_as_the_draft(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let mut flow = published("Escalate", alert_the_monitors_channels()).await?;
    let first = flows::published(&flow).await?.expect("a published version");

    let mut longer = Chain::default();
    longer.add("trigger", NodeKind::MonitorDown, None);
    longer.add("delay", NodeKind::Delay, Some(json!({ "seconds": 120 })));
    longer.add(
        "notify",
        NodeKind::Notify,
        Some(json!({ "targets": { "kind": "monitor_channels" }, "message": null })),
    );
    let longer = longer.into_graph();
    flows::save_draft(
        &mut flow,
        flows::DraftChanges {
            name: "Escalate".into(),
            description: None,
            stop_on_resolve: true,
            graph: longer.clone(),
            max_alerts_per_run: None,
            max_runs_per_hour: None,
        },
        None,
    )
    .await?;
    assert!(flows::publish(&mut flow, None).await?.is_ok());

    let other = published("Another", alert_the_monitors_channels()).await?;
    let foreign = flows::published(&other).await?.expect("a published version");
    let draft = flows::draft(&flow, None).await?;

    for version in [&foreign, &draft] {
        app.post(format!("/automations/{}/versions/{}/restoration", flow.id, version.id))
            .acting_as(&admin)
            .await
            .assert_status(404);
    }

    app.post(format!("/automations/{}/versions/{}/restoration", flow.id, first.id))
        .acting_as(&admin)
        .await
        .assert_redirect();

    assert_eq!(flows::draft(&flow, None).await?.graph, first.graph);
    let live = flows::published(&Flow::find_or_fail(flow.id).await?)
        .await?
        .expect("a published version");
    assert_eq!(live.graph, longer);
    assert_eq!(
        FlowVersion::query()
            .filter(FlowVersion::flow_id.eq(flow.id))
            .count()
            .await?,
        3
    );

    Ok(())
}

#[laravel::test]
async fn runs_are_listed_and_shown_with_what_each_step_did(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    Flow::query().delete().await?;
    let _queue = queue::fake().only::<SendAlert>();
    create!(NotificationChannel::factory() { name: "Ops" }).await?;
    let flow = published("Escalate", alert_the_monitors_channels()).await?;
    let other = published("Another", alert_the_monitors_channels()).await?;
    let (monitor, event) = outage("API").await?;
    matching::match_flows(&event).await?;
    let run = FlowRun::query()
        .filter(FlowRun::flow_id.eq(flow.id))
        .first_or_fail()
        .await?;

    let index = page(&app, &admin, &format!("/automations/{}/runs", flow.id)).await;
    assert_eq!(index["component"], "automations/runs/Index");
    assert_eq!(
        index["props"]["automation"],
        json!({ "id": flow.id, "name": "Escalate" })
    );
    assert_eq!(index["props"]["runs"].as_array().map(Vec::len), Some(1));
    assert_eq!(index["props"]["runs"][0]["id"], json!(run.id));
    assert_eq!(index["props"]["runs"][0]["status"], "completed");
    assert_eq!(index["props"]["runs"][0]["mode"], "live");
    assert_eq!(index["props"]["runs"][0]["monitor"]["id"], json!(monitor.id));

    let show = page(&app, &admin, &format!("/automations/{}/runs/{}", flow.id, run.id)).await;
    let props = &show["props"];
    assert_eq!(show["component"], "automations/runs/Show");
    assert_eq!(props["automation"]["id"], json!(flow.id));
    assert_eq!(props["version"]["number"], 1);
    assert_eq!(props["version"]["graph"], json!(alert_the_monitors_channels()));
    assert_eq!(props["trace"]["run"]["id"], json!(run.id));
    assert_eq!(props["trace"]["steps"].as_array().map(Vec::len), Some(2));
    assert_eq!(props["trace"]["steps"][1]["node_id"], "notify");
    assert_eq!(props["trace"]["steps"][1]["handle"], "next");
    assert_eq!(props["trace"]["steps"][1]["output"], json!({ "sent_to": ["Ops"] }));
    // The job that sends it has not run, so the alert is still on its way.
    assert_eq!(
        props["trace"]["steps"][1]["deliveries"],
        json!([{ "channel": "Ops", "status": "queued", "error": null, "backup_for": null }])
    );
    assert_eq!(props["catalog"].as_array().map(Vec::len), Some(15));
    assert_eq!(props["options"]["channels"].as_array().map(Vec::len), Some(1));

    app.get(format!("/automations/{}/runs/{}", other.id, run.id))
        .acting_as(&admin)
        .await
        .assert_status(404);

    Ok(())
}

#[laravel::test]
async fn a_quick_rule_saves_as_a_live_automation_and_opens_as_the_form_again(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let ops = NotificationChannel::factory().create().await?;
    let on_call = NotificationChannel::factory().create().await?;
    let off = NotificationChannel::factory().disabled().create().await?;
    let rule = json!({
        "name": "Page on-call",
        "scope": { "kind": "all" },
        "targets": { "kind": "channels", "channel_ids": [ops.id] },
        "delay_seconds": 120,
        "remind_every_seconds": 1800,
        "remind_max": 3,
        "notify_recovery": true,
        "escalate": { "after_seconds": 3600, "targets": { "kind": "channels", "channel_ids": [on_call.id] } },
    });

    let form = page(&app, &admin, "/automations/rules/create").await;
    assert_eq!(form["component"], "automations/rules/Create");
    assert_eq!(form["props"]["automation"], Value::Null);
    assert_eq!(
        form["props"]["rule"],
        json!({
            "name": "",
            "scope": { "kind": "all" },
            "targets": { "kind": "monitor_channels" },
            "delay_seconds": 0,
            "remind_every_seconds": null,
            "remind_max": null,
            "notify_recovery": true,
            "escalate": null,
        })
    );
    assert_eq!(form["props"]["options"]["channels"].as_array().map(Vec::len), Some(3));

    let mut refused = rule.clone();
    refused["targets"] = json!({ "kind": "channels", "channel_ids": [] });
    refused["escalate"]["targets"] = json!({ "kind": "channels", "channel_ids": [off.id] });
    app.post("/automations/rules")
        .acting_as(&admin)
        .json(refused.clone())
        .await
        .assert_invalid(&["targets"]);
    refused["targets"] = rule["targets"].clone();
    app.post("/automations/rules")
        .acting_as(&admin)
        .json(refused)
        .await
        .assert_invalid(&["escalate"]);
    app.assert_database_count("flows", 10).await;

    app.post("/automations/rules")
        .acting_as(&admin)
        .json(rule.clone())
        .await
        .assert_redirect_to("/automations");

    let flow = Flow::query()
        .filter(Flow::name.eq("Page on-call"))
        .first_or_fail()
        .await?;
    assert_eq!(flow.origin, FlowOrigin::Rule);
    assert!(flow.enabled);
    let version = flows::published(&flow).await?.expect("a published version");
    assert!(!version.stop_on_resolve);
    assert_eq!(flows::issues(&version.graph).await?, []);

    let edit = format!("/automations/{}/rule/edit", flow.id);
    let form = page(&app, &admin, &edit).await;
    assert_eq!(form["component"], "automations/rules/Edit");
    assert_eq!(
        form["props"]["automation"],
        json!({ "id": flow.id, "name": "Page on-call" })
    );
    assert_eq!(form["props"]["rule"], rule);

    let mut changed = rule.clone();
    changed["name"] = json!("Page on-call sooner");
    changed["escalate"] = Value::Null;
    changed["notify_recovery"] = json!(false);
    app.put(format!("/automations/{}/rule", flow.id))
        .acting_as(&admin)
        .json(changed.clone())
        .await
        .assert_redirect_to("/automations");

    let flow = Flow::find_or_fail(flow.id).await?;
    assert_eq!(flow.name, "Page on-call sooner");
    let version = flows::published(&flow).await?.expect("a published version");
    assert!(version.stop_on_resolve);
    assert_eq!(version.number, 2);
    assert!(version.graph.node("escalate").is_none());
    assert_eq!(page(&app, &admin, &edit).await["props"]["rule"], changed);

    // An automation drawn on the canvas has no form to go back to.
    let drawn = published("Drawn", alert_the_monitors_channels()).await?;
    app.get(format!("/automations/{}/rule/edit", drawn.id))
        .acting_as(&admin)
        .await
        .assert_status(404);

    Ok(())
}

#[laravel::test]
async fn an_automations_limits_can_be_changed_and_taken_off(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let flow = published("Escalate", alert_the_monitors_channels()).await?;
    let edit = format!("/automations/{}/edit", flow.id);
    let url = format!("/automations/{}", flow.id);
    let draft = |extra: Value| {
        let mut draft = json!({
            "name": "Escalate",
            "description": null,
            "stop_on_resolve": true,
            "graph": alert_the_monitors_channels(),
        });
        draft
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().cloned().unwrap());
        draft
    };

    app.put(&url)
        .acting_as(&admin)
        .from(&edit)
        .json(draft(json!({ "max_alerts_per_run": 8, "max_runs_per_hour": 1000 })))
        .follow_redirects()
        .await
        .assert_inertia()
        .equals("automation.max_alerts_per_run", 8)
        .equals("automation.max_runs_per_hour", 1000);

    // Left out, the limits stay; sent as null, the automation has none.
    app.put(&url)
        .acting_as(&admin)
        .from(&edit)
        .json(draft(json!({})))
        .await
        .assert_redirect_to(&edit);
    let saved = Flow::find_or_fail(flow.id).await?;
    assert_eq!(
        (saved.max_alerts_per_run, saved.max_runs_per_hour),
        (Some(8), Some(1000))
    );

    app.put(&url)
        .acting_as(&admin)
        .from(&edit)
        .json(draft(json!({ "max_alerts_per_run": null, "max_runs_per_hour": null })))
        .await
        .assert_redirect_to(&edit);
    let saved = Flow::find_or_fail(flow.id).await?;
    assert_eq!((saved.max_alerts_per_run, saved.max_runs_per_hour), (None, None));

    for (extra, field) in [
        (json!({ "max_alerts_per_run": 0 }), "max_alerts_per_run"),
        (json!({ "max_alerts_per_run": 10_001 }), "max_alerts_per_run"),
        (json!({ "max_runs_per_hour": 0 }), "max_runs_per_hour"),
        (json!({ "max_runs_per_hour": 10_001 }), "max_runs_per_hour"),
    ] {
        app.put(&url)
            .acting_as(&admin)
            .from(&edit)
            .json(draft(extra))
            .await
            .assert_invalid(&[field]);
    }

    Ok(())
}

#[laravel::test]
async fn stopping_on_a_resolve_is_drafted_and_takes_effect_when_published(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let flow = published("Escalate", alert_the_monitors_channels()).await?;
    let edit = format!("/automations/{}/edit", flow.id);

    app.put(format!("/automations/{}", flow.id))
        .acting_as(&admin)
        .from(&edit)
        .json(json!({
            "name": "Escalate",
            "description": null,
            "stop_on_resolve": false,
            "graph": alert_the_monitors_channels(),
        }))
        .follow_redirects()
        .await
        .assert_inertia()
        .equals("draft.stop_on_resolve", false)
        .equals("published.stop_on_resolve", true);

    // The graph is the same, and still there is something to publish.
    let overview = page(&app, &admin, "/automations").await;
    let listed = overview["props"]["automations"]
        .as_array()
        .and_then(|automations| automations.iter().find(|automation| automation["id"] == json!(flow.id)))
        .cloned()
        .unwrap_or_default();
    assert_eq!(listed["has_unpublished_changes"], true);
    let live = flows::published(&Flow::find_or_fail(flow.id).await?)
        .await?
        .expect("a published version");
    assert!(live.stop_on_resolve);

    app.post(format!("/automations/{}/publication", flow.id))
        .acting_as(&admin)
        .from(&edit)
        .follow_redirects()
        .await
        .assert_inertia()
        .flash("toast.key", "automation_published")
        .equals("published.number", 2)
        .equals("published.stop_on_resolve", false);

    Ok(())
}

#[laravel::test]
async fn a_run_shows_which_alert_went_to_a_backup_channel(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    Flow::query().delete().await?;
    let _http = client::fake().with("hooks.example.com/*", 500);
    let _mail = mail::fake();
    let queue = queue::fake().only::<SendAlert>();
    let backup = create!(NotificationChannel::factory() { name: "Mail", enabled: false }).await?;
    let slack = create!(NotificationChannel::factory() {
        name: "Slack",
        retry_attempts: 1_i16,
        backup_channel_id: Some(backup.id),
    })
    .await?;
    let flow = published("Down alerts", alert_the_monitors_channels()).await?;
    let (_, event) = outage("API").await?;
    matching::match_flows(&event).await?;
    let run = FlowRun::query().first_or_fail().await?;
    let delivery = AlertDelivery::query().first_or_fail().await?;
    // The backup was off when the outage began, so the alert went to Slack alone.
    assert_eq!(delivery.notification_channel_id, Some(slack.id));
    let mut backup = backup;
    update!(backup { enabled: true }).await?;

    app.job(SendAlert {
        channel_id: slack.id,
        alert: Alert::test(),
        delivery_id: Some(delivery.id),
    })
    .await
    .assert_failed();
    queue.assert_pushed_where::<SendAlert>(|job| job.channel_id == backup.id);

    let show = page(&app, &admin, &format!("/automations/{}/runs/{}", flow.id, run.id)).await;
    let deliveries = &show["props"]["trace"]["steps"][1]["deliveries"];
    assert_eq!(deliveries[0]["channel"], "Slack");
    assert_eq!(deliveries[0]["status"], "failed");
    assert!(
        deliveries[0]["error"]
            .as_str()
            .is_some_and(|error| error.contains("500"))
    );
    assert_eq!(
        deliveries[1],
        json!({ "channel": "Mail", "status": "queued", "error": null, "backup_for": "Slack" })
    );

    Ok(())
}

#[laravel::test]
async fn a_monitor_page_says_who_hears_of_an_outage(app: Application) -> laravel::Result<()> {
    let viewer = User::factory().viewer().create().await?;
    let ops = create!(NotificationChannel::factory() { name: "Ops" }).await?;
    NotificationChannel::factory().disabled().create().await?;
    NotificationChannel::factory().create().await?;
    let monitor = create!(Monitor::factory() { alert_all_channels: false }).await?;
    monitor.notification_channels().attach([&ops]).await?;
    let url = format!("/monitors/{}", monitor.id);
    let names = |page: &Value| -> Vec<String> {
        page["props"]["alerting"]["automations"]
            .as_array()
            .expect("the automations are a list")
            .iter()
            .map(|automation| automation["name"].as_str().unwrap_or_default().to_owned())
            .collect()
    };

    let before = names(&page(&app, &viewer, &url).await);
    published("Page the on-call", alert_the_monitors_channels()).await?;
    let mut switched_off = published("Switched off", alert_the_monitors_channels()).await?;
    flows::enable(&mut switched_off, false, None).await?;
    let after = page(&app, &viewer, &url).await;

    assert!(!before.contains(&"Page the on-call".to_owned()));
    assert!(names(&after).contains(&"Page the on-call".to_owned()));
    assert!(!names(&after).contains(&"Switched off".to_owned()));
    assert_eq!(after["props"]["alerting"]["all_channels"], json!(false));
    assert_eq!(
        after["props"]["alerting"]["channels"],
        json!([{ "id": ops.id, "name": "Ops", "kind": "webhook" }])
    );
    assert_eq!(after["props"]["alerting"]["names_channels"], json!(false));

    let mut on_call = published("Call someone", alert_channel(&ops)).await?;
    let named = page(&app, &viewer, &url).await;
    assert_eq!(named["props"]["alerting"]["names_channels"], json!(true));
    flows::enable(&mut on_call, false, None).await?;
    let silenced = page(&app, &viewer, &url).await;
    assert_eq!(silenced["props"]["alerting"]["names_channels"], json!(false));

    Ok(())
}
