use app::automations::catalog::NodeKind;
use app::automations::graph::Graph;
use app::automations::options::References;
use app::automations::templates::{Chain, TemplateKey};
use app::automations::validation::{GraphIssue, MAX_DEPTH, MAX_NODES, validate};
use app::models::{NotificationChannel, Tag};
use laravel::model::create;
use laravel::testing::prelude::*;
use serde_json::Value;

fn notify(targets: Value) -> Option<Value> {
    Some(json!({ "targets": targets, "message": null }))
}

fn monitor_channels() -> Option<Value> {
    notify(json!({ "kind": "monitor_channels" }))
}

fn alerting() -> Chain {
    let mut chain = Chain::default();
    chain.add("trigger", NodeKind::MonitorDown, None);
    chain.add("notify", NodeKind::Notify, monitor_channels());

    chain
}

/// The issues of a graph as `(node or edge, code)`, which is what tells them apart.
fn found(graph: &Graph, references: &References) -> Vec<(String, &'static str)> {
    validate(graph, references).into_iter().map(named).collect()
}

fn named(issue: GraphIssue) -> (String, &'static str) {
    (issue.node_id.or(issue.edge_id).unwrap_or_default(), issue.code)
}

fn has(issues: &[(String, &'static str)], at: &str, code: &str) -> bool {
    issues.iter().any(|(place, found)| place == at && *found == code)
}

#[test]
fn the_templates_have_nothing_wrong_but_what_is_left_to_fill_in() {
    let references = References::default();

    for key in TemplateKey::ALL {
        let issues = found(&key.graph(), &references);
        let expected: &[(&str, &str)] = match key {
            TemplateKey::Blank => &[("", "no_trigger")],
            TemplateKey::EscalateAfter => &[("escalate", "missing_targets")],
            _ => &[],
        };
        let expected: Vec<(String, &str)> = expected.iter().map(|(at, code)| ((*at).to_owned(), *code)).collect();

        assert_eq!(issues, expected, "{key:?}");
    }
}

#[test]
fn a_graph_needs_one_trigger_that_leads_to_an_action() {
    let references = References::default();

    let mut two = alerting();
    two.add("second", NodeKind::MonitorUp, None);
    let issues = found(&two.into_graph(), &references);
    assert!(has(&issues, "second", "several_triggers"), "{issues:?}");
    // The edge the chain drew into the second trigger is wrong as well.
    assert!(has(&issues, "notify.next-second", "invalid_edge"), "{issues:?}");

    let mut idle = Chain::default();
    idle.add("trigger", NodeKind::MonitorDown, None);
    idle.add("delay", NodeKind::Delay, None);
    assert!(has(&found(&idle.into_graph(), &references), "", "no_actions"));

    let mut stray = alerting().into_graph();
    let mut loose = Chain::default();
    loose.add("loose", NodeKind::Delay, None);
    stray.nodes.extend(loose.into_graph().nodes);
    assert_eq!(found(&stray, &references), [("loose".to_owned(), "unreachable")]);
}

#[test]
fn edges_must_join_nodes_by_handles_they_have() {
    let references = References::default();

    let mut chain = alerting();
    chain.connect("notify", "resolved", "trigger");
    chain.connect("notify", "next", "nowhere");
    let issues = validate(&chain.into_graph(), &references);

    let detail = |edge: &str| {
        issues
            .iter()
            .filter(|issue| issue.edge_id.as_deref() == Some(edge) && issue.code == "invalid_edge")
            .map(|issue| issue.params["detail"].clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        detail("notify.resolved-trigger"),
        [json!("handle"), json!("into_trigger")]
    );
    assert_eq!(detail("notify.next-nowhere"), [json!("dangling")]);
}

#[test]
fn a_node_id_cannot_read_like_a_step_the_run_adds() {
    let references = References::default();

    // A delay called `wait` leaves in a step called `wait:left`, and a reminder's rounds are `remind#1` and on.
    for id in ["wait:left", "remind#1", ""] {
        let mut chain = Chain::default();
        chain.add("trigger", NodeKind::MonitorDown, None);
        chain.add(id, NodeKind::Notify, monitor_channels());

        assert_eq!(
            found(&chain.into_graph(), &references),
            [(id.to_owned(), "invalid_node_id")]
        );
    }
}

#[test]
fn a_loop_is_reported_on_the_nodes_in_it() {
    let mut chain = alerting();
    chain.add("delay", NodeKind::Delay, None);
    chain.connect("delay", "next", "notify");

    let issues = found(&chain.into_graph(), &References::default());

    assert!(has(&issues, "notify", "cycle"), "{issues:?}");
    assert!(has(&issues, "delay", "cycle"), "{issues:?}");
    assert!(!has(&issues, "trigger", "cycle"), "{issues:?}");
}

#[test]
fn a_graph_has_limits_to_its_size_and_depth() {
    let references = References::default();

    let mut deep = Chain::default();
    deep.add("trigger", NodeKind::MonitorDown, None);
    for step in 1..MAX_DEPTH {
        deep.add(&format!("delay_{step}"), NodeKind::Delay, None);
    }
    deep.add("notify", NodeKind::Notify, monitor_channels());
    assert_eq!(found(&deep.into_graph(), &references), [(String::new(), "too_deep")]);

    let mut wide = alerting();
    for step in 0..MAX_NODES {
        wide.back_to("trigger", "next");
        wide.add(&format!("notify_{step}"), NodeKind::Notify, monitor_channels());
    }
    assert_eq!(
        found(&wide.into_graph(), &references),
        [(String::new(), "too_many_nodes")]
    );
}

#[test]
fn node_settings_are_checked() {
    let references = References::default();

    let mut chain = Chain::default();
    chain.add(
        "trigger",
        NodeKind::MonitorDown,
        Some(json!({ "scope": { "kind": "tag", "ids": [] } })),
    );
    chain.add("delay", NodeKind::Delay, Some(json!({ "seconds": 0 })));
    chain.add(
        "condition",
        NodeKind::Condition,
        Some(json!({ "match": "all", "rules": [] })),
    );
    chain.add(
        "notify",
        NodeKind::Notify,
        Some(json!({
            "targets": { "kind": "channels", "channel_ids": [] },
            "message": { "title": "{{ monitor.name }} is {{ monitor.mood }}", "body": null },
        })),
    );
    chain.add(
        "remind",
        NodeKind::Remind,
        Some(json!({ "targets": { "kind": "monitor_channels" }, "interval_seconds": 5, "max_times": 0, "message": null })),
    );
    chain.add("broken", NodeKind::Delay, Some(json!({ "minutes": "soon" })));
    let mut graph = chain.into_graph();
    graph.nodes[5].kind = "logic.teleport".into();

    let issues = validate(&graph, &references);
    let codes: Vec<(String, &str)> = issues.iter().cloned().map(named).collect();

    assert!(has(&codes, "trigger", "empty_scope"), "{codes:?}");
    assert!(has(&codes, "delay", "invalid_config"), "{codes:?}");
    assert!(has(&codes, "condition", "empty_condition"), "{codes:?}");
    assert!(has(&codes, "notify", "missing_targets"), "{codes:?}");
    assert!(has(&codes, "notify", "unknown_variable"), "{codes:?}");
    assert!(has(&codes, "broken", "unknown_node"), "{codes:?}");
    assert_eq!(
        codes
            .iter()
            .filter(|(at, code)| at == "remind" && *code == "invalid_config")
            .count(),
        2
    );

    let variable = issues
        .iter()
        .find(|issue| issue.code == "unknown_variable")
        .expect("an unknown variable");
    assert_eq!(variable.params["variable"], "monitor.mood");
}

#[test]
fn a_recovery_follow_up_only_fits_an_outage() {
    let mut chain = Chain::default();
    chain.add("trigger", NodeKind::CertificateExpiring, None);
    chain.add("wait", NodeKind::WaitForResolve, None);

    let issues = found(&chain.into_graph(), &References::default());

    assert!(has(&issues, "wait", "invalid_config"), "{issues:?}");
}

#[test]
fn subscribers_are_only_told_when_something_goes_down() {
    for trigger in NodeKind::ALL.into_iter().filter(|kind| kind.is_trigger()) {
        let mut chain = Chain::default();
        chain.add("trigger", trigger, None);
        chain.add("subscribers", NodeKind::NotifySubscribers, None);
        let issues = found(&chain.into_graph(), &References::default());

        assert_eq!(
            issues.is_empty(),
            matches!(trigger, NodeKind::MonitorDown | NodeKind::ServiceDown),
            "{}: {issues:?}",
            trigger.name()
        );
    }
}

#[laravel::test]
async fn what_a_graph_points_at_must_exist_and_be_in_use(_app: Application) -> laravel::Result<()> {
    let channel = NotificationChannel::factory().create().await?;
    let off = NotificationChannel::factory().disabled().create().await?;
    let tag = create!(Tag { name: "production" }).await?;
    let gone = laravel::str::uuid7();
    let references = References::load().await?;

    let mut fine = Chain::default();
    fine.add(
        "trigger",
        NodeKind::MonitorDown,
        Some(json!({ "scope": { "kind": "tag", "ids": [tag.id] } })),
    );
    fine.add(
        "notify",
        NodeKind::Notify,
        notify(json!({ "kind": "channels", "channel_ids": [channel.id] })),
    );
    assert_eq!(found(&fine.into_graph(), &references), []);

    let mut stale = Chain::default();
    stale.add(
        "trigger",
        NodeKind::MonitorDown,
        Some(json!({ "scope": { "kind": "tag", "ids": [gone] } })),
    );
    stale.add(
        "notify",
        NodeKind::Notify,
        notify(json!({ "kind": "channels", "channel_ids": [channel.id, off.id, gone] })),
    );

    assert_eq!(
        found(&stale.into_graph(), &references),
        [
            ("trigger".to_owned(), "invalid_config"),
            ("notify".to_owned(), "disabled_channel"),
            ("notify".to_owned(), "unknown_channel"),
        ]
    );

    Ok(())
}
