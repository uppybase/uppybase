//! TEMPORARY: renders the automations pages with fixture props until the real handlers land.

use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use serde_json::{Value, json};

pub async fn index() -> Page {
    inertia::render(
        "automations/Index",
        props! {
            automations => json!([
                {
                    "id": "a1", "name": "Escalate production outages", "description": "Slack first, PagerDuty if it lasts.",
                    "enabled": true, "origin": "custom", "trigger_type": "trigger.monitor_down",
                    "scope": { "kind": "tag", "ids": ["t1"] }, "scope_labels": ["production"],
                    "published_version": 3, "has_unpublished_changes": false,
                    "last_run": run("r1", 3, "completed", "2026-12-07T08:12:00Z", Some("2026-12-07T08:40:00Z"), None, None),
                    "runs_last_7_days": 14, "updated_at": "2026-12-06T10:00:00Z"
                },
                {
                    "id": "a2", "name": "Certificate renewals", "description": null,
                    "enabled": true, "origin": "template", "trigger_type": "trigger.certificate_expiring",
                    "scope": { "kind": "all" }, "scope_labels": [],
                    "published_version": 1, "has_unpublished_changes": true,
                    "last_run": run("r2", 1, "failed", "2026-12-05T06:00:00Z", Some("2026-12-05T06:00:02Z"), None, Some("Slack answered 404 channel_not_found")),
                    "runs_last_7_days": 2, "updated_at": "2026-12-07T09:00:00Z"
                },
                {
                    "id": "a3", "name": "Staging heads-up", "description": null,
                    "enabled": false, "origin": "rule", "trigger_type": "trigger.monitor_down",
                    "scope": { "kind": "environment", "ids": ["e2"] }, "scope_labels": ["Staging"],
                    "published_version": null, "has_unpublished_changes": true,
                    "last_run": null, "runs_last_7_days": 0, "updated_at": "2026-12-04T09:00:00Z"
                }
            ]),
            silent_monitors => json!([
                { "id": "m4", "name": "Checkout worker" },
                { "id": "m5", "name": "api.example.com certificate" }
            ]),
        },
    )
}

pub async fn create() -> Page {
    inertia::render(
        "automations/Create",
        props! {
            templates => json!([
                { "key": "down_and_up", "graph": template_down_and_up() },
                { "key": "remind_until_resolved", "graph": template_remind() },
                { "key": "escalate_after", "graph": escalation_graph() },
                { "key": "certificate_expiring", "graph": template_certificate() },
                { "key": "blank", "graph": { "schema": 1, "nodes": [], "edges": [] } }
            ]),
            catalog => catalog(),
        },
    )
}

pub async fn edit(Params(id): Params<String>) -> Page {
    edit_page(&id, Value::Null)
}

pub async fn test_run(Params(id): Params<String>) -> Page {
    edit_page(
        &id,
        json!({
            "run": run("t1", 4, "completed", "2026-12-07T09:30:00Z", Some("2026-12-07T09:30:01Z"), None, None)
                .as_object().cloned().map(|mut run| { run.insert("mode".into(), json!("test")); Value::Object(run) }),
            "steps": [
                step("n_trig", "succeeded", Some("next"), json!({ "monitor": "Shop API" }), "2026-12-07T09:30:00Z"),
                step("n_wait", "succeeded", Some("next"), json!({ "waited": "2 minutes" }), "2026-12-07T09:30:00Z"),
                step("n_cond", "succeeded", Some("true"), json!({ "matched": "Environment is Production" }), "2026-12-07T09:30:00Z"),
                step("n_slack", "succeeded", Some("next"), json!({ "would_send_to": ["Ops Slack", "On-call email"] }), "2026-12-07T09:30:00Z"),
                step("n_hold", "succeeded", Some("timeout"), json!({ "outcome": "timeout" }), "2026-12-07T09:30:01Z"),
                step("n_page", "succeeded", Some("next"), json!({ "would_send_to": ["PagerDuty"] }), "2026-12-07T09:30:01Z"),
                step("n_remind", "waiting", None, json!({ "would_send_to": ["PagerDuty"], "times": 4 }), "2026-12-07T09:30:01Z")
            ]
        }),
    )
}

fn edit_page(id: &str, test_run: Value) -> Page {
    let (name, graph, published, issues) = match id {
        "a2" => (
            "Certificate renewals",
            json!({ "schema": 1, "nodes": [
                node("n_c1", "trigger.certificate_expiring", json!({ "scope": { "kind": "all" } }), 0, 0),
                node("n_c2", "action.notify", json!({ "targets": { "kind": "channels", "channel_ids": [] }, "message": { "title": "{{ monitor.name }} certificate expires in {{ certificate.days_lft }} days", "body": null } }), 320, 0),
                node("n_c3", "logic.delay", json!({ "seconds": 86400 }), 320, 180)
            ], "edges": [ edge("e_c1", "n_c1", "next", "n_c2") ] }),
            Some(
                json!({ "id": "v1", "number": 1, "graph": template_certificate(), "published_at": "2026-11-20T10:00:00Z", "published_by": "Test User" }),
            ),
            json!([
                { "node_id": "n_c2", "edge_id": null, "code": "missing_targets", "params": {} },
                { "node_id": "n_c2", "edge_id": null, "code": "unknown_variable", "params": { "variable": "certificate.days_lft" } },
                { "node_id": "n_c3", "edge_id": null, "code": "unreachable", "params": {} }
            ]),
        ),
        "a3" => (
            "Staging heads-up",
            json!({ "schema": 1, "nodes": [], "edges": [] }),
            None,
            json!([{ "node_id": null, "edge_id": null, "code": "no_trigger", "params": {} }]),
        ),
        _ => (
            "Escalate production outages",
            escalation_graph(),
            Some(
                json!({ "id": "v3", "number": 3, "graph": escalation_graph(), "published_at": "2026-12-01T10:00:00Z", "published_by": "Test User" }),
            ),
            json!([]),
        ),
    };

    inertia::render(
        "automations/Edit",
        props! {
            automation => json!({ "id": id, "name": name, "description": null, "enabled": id != "a3", "origin": "custom", "stop_on_resolve": true }),
            draft => json!({ "id": "draft", "number": 4, "graph": graph, "published_at": null, "published_by": null }),
            published => published,
            versions => json!([
                { "id": "v3", "number": 3, "published_at": "2026-12-01T10:00:00Z", "published_by": "Test User" },
                { "id": "v2", "number": 2, "published_at": "2026-11-24T15:20:00Z", "published_by": "Test User" },
                { "id": "v1", "number": 1, "published_at": "2026-11-20T10:00:00Z", "published_by": null }
            ]),
            catalog => catalog(),
            options => options(),
            issues => issues,
            test_run => test_run,
            recent_runs => json!([
                run("r1", 3, "completed", "2026-12-07T08:12:00Z", Some("2026-12-07T08:40:00Z"), None, None),
                run("r3", 3, "cancelled", "2026-12-06T22:01:00Z", Some("2026-12-06T22:03:00Z"), Some("resolved"), None)
            ]),
        },
    )
}

pub async fn runs() -> Page {
    inertia::render(
        "automations/runs/Index",
        props! {
            automation => json!({ "id": "a1", "name": "Escalate production outages" }),
            runs => json!([
                run("r4", 3, "waiting", "2026-12-07T09:02:00Z", None, None, None),
                run("r1", 3, "completed", "2026-12-07T08:12:00Z", Some("2026-12-07T08:40:00Z"), None, None),
                run("r3", 3, "cancelled", "2026-12-06T22:01:00Z", Some("2026-12-06T22:03:00Z"), Some("resolved"), None),
                run("r2", 2, "failed", "2026-12-05T06:00:00Z", Some("2026-12-05T06:00:02Z"), None, Some("Slack answered 404 channel_not_found")),
                run("r5", 2, "running", "2026-12-07T09:10:00Z", None, None, None)
            ]),
        },
    )
}

pub async fn run_show() -> Page {
    inertia::render(
        "automations/runs/Show",
        props! {
            automation => json!({ "id": "a1", "name": "Escalate production outages" }),
            version => json!({ "id": "v3", "number": 3, "graph": escalation_graph(), "published_at": "2026-12-01T10:00:00Z", "published_by": "Test User" }),
            trace => json!({
                "run": run("r1", 3, "completed", "2026-12-07T08:12:00Z", Some("2026-12-07T08:40:00Z"), None, None),
                "steps": [
                    step("n_trig", "succeeded", Some("next"), json!({ "monitor": "Shop API", "incident": "#412" }), "2026-12-07T08:12:00Z"),
                    step("n_wait", "succeeded", Some("next"), json!({ "waited": "2 minutes" }), "2026-12-07T08:12:00Z"),
                    step("n_cond", "succeeded", Some("true"), json!({ "matched": "Environment is Production" }), "2026-12-07T08:14:00Z"),
                    step("n_slack", "succeeded", Some("next"), json!({ "sent_to": ["Ops Slack", "On-call email"] }), "2026-12-07T08:14:01Z"),
                    step("n_hold", "succeeded", Some("resolved"), json!({ "outcome": "resolved" }), "2026-12-07T08:14:02Z"),
                    step("n_recovered", "failed", None, Value::Null, "2026-12-07T08:40:00Z")
                ]
            }),
            catalog => catalog(),
            options => options(),
        },
    )
}

pub async fn rule_create() -> Page {
    inertia::render(
        "automations/rules/Create",
        props! {
            automation => Value::Null,
            rule => json!({
                "name": "", "scope": { "kind": "all" }, "targets": { "kind": "monitor_channels" },
                "delay_seconds": 0, "remind_every_seconds": null, "remind_max": null,
                "notify_recovery": true, "escalate": null
            }),
            options => options(),
        },
    )
}

pub async fn rule_edit() -> Page {
    inertia::render(
        "automations/rules/Edit",
        props! {
            automation => json!({ "id": "a3", "name": "Staging heads-up" }),
            rule => json!({
                "name": "Staging heads-up", "scope": { "kind": "environment", "ids": ["e2"] },
                "targets": { "kind": "channels", "channel_ids": ["c1"] },
                "delay_seconds": 300, "remind_every_seconds": 3600, "remind_max": 3,
                "notify_recovery": true,
                "escalate": { "after_seconds": 1800, "targets": { "kind": "channels", "channel_ids": ["c3"] } }
            }),
            options => options(),
        },
    )
}

pub async fn store() -> Redirect {
    Redirect::to("/automations/a1/edit")
}

pub async fn back() -> Redirect {
    Redirect::back()
}

pub async fn to_index() -> Redirect {
    Redirect::to("/automations")
}

fn run(
    id: &str,
    version: u32,
    status: &str,
    started_at: &str,
    finished_at: Option<&str>,
    reason: Option<&str>,
    error: Option<&str>,
) -> Value {
    json!({
        "id": id, "flow_version_number": version, "mode": "live", "status": status,
        "event_type": "trigger.monitor_down", "monitor": { "id": "m1", "name": "Shop API" },
        "incident_id": "i412", "reason": reason, "error": error,
        "started_at": started_at, "finished_at": finished_at
    })
}

fn step(node_id: &str, status: &str, handle: Option<&str>, output: Value, at: &str) -> Value {
    json!({
        "node_id": node_id, "status": status, "handle": handle, "output": output,
        "error": if status == "failed" { Some("Discord answered 401 Unauthorized") } else { None },
        "started_at": at, "finished_at": if status == "waiting" { None } else { Some(at) }
    })
}

fn node(id: &str, kind: &str, config: Value, x: i32, y: i32) -> Value {
    json!({ "id": id, "type": kind, "version": 1, "config": config, "position": { "x": x, "y": y } })
}

fn edge(id: &str, source: &str, handle: &str, target: &str) -> Value {
    json!({ "id": id, "source": source, "source_handle": handle, "target": target })
}

fn channels(ids: &[&str]) -> Value {
    json!({ "kind": "channels", "channel_ids": ids })
}

fn escalation_graph() -> Value {
    json!({ "schema": 1, "nodes": [
        node("n_trig", "trigger.monitor_down", json!({ "scope": { "kind": "tag", "ids": ["t1"] } }), 0, 80),
        node("n_wait", "logic.delay", json!({ "seconds": 120 }), 300, 80),
        node("n_cond", "logic.condition", json!({ "match": "all", "rules": [{ "field": "environment", "operator": "in", "value": ["e1"] }] }), 600, 80),
        node("n_slack", "action.notify", json!({ "targets": channels(&["c1", "c2"]), "message": null }), 900, 0),
        node("n_own", "action.notify", json!({ "targets": { "kind": "monitor_channels" }, "message": null }), 900, 220),
        node("n_hold", "logic.wait_for_resolve", json!({ "timeout_seconds": 900 }), 1200, 0),
        node("n_recovered", "action.notify_alerted", json!({ "message": { "title": "{{ monitor.name }} is back up", "body": "Down for {{ incident.down_for }}." } }), 1500, -80),
        node("n_page", "action.notify", json!({ "targets": channels(&["c3"]), "message": null }), 1500, 100),
        node("n_remind", "action.remind", json!({ "targets": channels(&["c3"]), "interval_seconds": 1800, "max_times": 4, "message": null }), 1800, 100)
    ], "edges": [
        edge("e1", "n_trig", "next", "n_wait"),
        edge("e2", "n_wait", "next", "n_cond"),
        edge("e3", "n_cond", "true", "n_slack"),
        edge("e4", "n_cond", "false", "n_own"),
        edge("e5", "n_slack", "next", "n_hold"),
        edge("e6", "n_hold", "resolved", "n_recovered"),
        edge("e7", "n_hold", "timeout", "n_page"),
        edge("e8", "n_page", "next", "n_remind")
    ] })
}

fn template_down_and_up() -> Value {
    json!({ "schema": 1, "nodes": [
        node("n_1", "trigger.monitor_down", json!({ "scope": { "kind": "all" } }), 0, 0),
        node("n_2", "action.notify", json!({ "targets": { "kind": "monitor_channels" }, "message": null }), 300, 0),
        node("n_3", "logic.wait_for_resolve", json!({ "timeout_seconds": 86400 }), 600, 0),
        node("n_4", "action.notify_alerted", json!({ "message": null }), 900, 0)
    ], "edges": [
        edge("e_1", "n_1", "next", "n_2"), edge("e_2", "n_2", "next", "n_3"), edge("e_3", "n_3", "resolved", "n_4")
    ] })
}

fn template_remind() -> Value {
    json!({ "schema": 1, "nodes": [
        node("n_1", "trigger.monitor_down", json!({ "scope": { "kind": "all" } }), 0, 0),
        node("n_2", "action.notify", json!({ "targets": { "kind": "monitor_channels" }, "message": null }), 300, 0),
        node("n_3", "action.remind", json!({ "targets": { "kind": "monitor_channels" }, "interval_seconds": 3600, "max_times": null, "message": null }), 600, 0)
    ], "edges": [ edge("e_1", "n_1", "next", "n_2"), edge("e_2", "n_2", "next", "n_3") ] })
}

fn template_certificate() -> Value {
    json!({ "schema": 1, "nodes": [
        node("n_1", "trigger.certificate_expiring", json!({ "scope": { "kind": "all" } }), 0, 0),
        node("n_2", "action.notify", json!({ "targets": { "kind": "monitor_channels" }, "message": null }), 300, 0)
    ], "edges": [ edge("e_1", "n_1", "next", "n_2") ] })
}

fn catalog() -> Value {
    let monitor_variables = json!([
        { "path": "monitor.name", "example": "Shop API" },
        { "path": "monitor.url", "example": "https://shop.example.com/health" },
        { "path": "monitor.group", "example": "Storefront" },
        { "path": "monitor.environment", "example": "Production" },
        { "path": "incident.started_at", "example": "Dec 7, 09:12" },
        { "path": "incident.down_for", "example": "4 minutes" },
        { "path": "check.message", "example": "HTTP 503 Service Unavailable" }
    ]);
    let certificate_variables = json!([
        { "path": "monitor.name", "example": "Shop API" },
        { "path": "certificate.host", "example": "shop.example.com" },
        { "path": "certificate.expires_at", "example": "Dec 21, 2026" },
        { "path": "certificate.days_left", "example": "14" }
    ]);
    let next = json!([{ "id": "next", "primary": true }]);
    let scope = json!({ "scope": { "kind": "all" } });
    let trigger = |kind: &str, variables: &Value| json!({ "type": kind, "category": "trigger", "version": 1, "handles": next, "default_config": scope, "variables": variables, "allowed_after": [] });

    json!([
        trigger("trigger.monitor_down", &monitor_variables),
        trigger("trigger.monitor_up", &monitor_variables),
        trigger("trigger.certificate_expiring", &certificate_variables),
        trigger("trigger.certificate_renewed", &certificate_variables),
        { "type": "logic.condition", "category": "logic", "version": 1,
          "handles": [{ "id": "true", "primary": true }, { "id": "false", "primary": false }],
          "default_config": { "match": "all", "rules": [] }, "variables": [], "allowed_after": [] },
        { "type": "logic.delay", "category": "logic", "version": 1, "handles": next,
          "default_config": { "seconds": 300 }, "variables": [], "allowed_after": [] },
        { "type": "logic.wait_for_resolve", "category": "logic", "version": 1,
          "handles": [{ "id": "resolved", "primary": false }, { "id": "timeout", "primary": true }],
          "default_config": { "timeout_seconds": 900 }, "variables": [], "allowed_after": [] },
        { "type": "action.notify", "category": "action", "version": 1, "handles": next,
          "default_config": { "targets": { "kind": "monitor_channels" }, "message": null }, "variables": [], "allowed_after": [] },
        { "type": "action.notify_alerted", "category": "action", "version": 1, "handles": next,
          "default_config": { "message": null }, "variables": [], "allowed_after": [] },
        { "type": "action.remind", "category": "action", "version": 1, "handles": [],
          "default_config": { "targets": { "kind": "monitor_channels" }, "interval_seconds": 1800, "max_times": 3, "message": null },
          "variables": [], "allowed_after": [] }
    ])
}

fn options() -> Value {
    json!({
        "channels": [
            { "id": "c1", "name": "Ops Slack", "kind": "slack", "enabled": true },
            { "id": "c2", "name": "On-call email", "kind": "email", "enabled": true },
            { "id": "c3", "name": "PagerDuty", "kind": "pagerduty", "enabled": true },
            { "id": "c4", "name": "Status Discord", "kind": "discord", "enabled": false }
        ],
        "monitors": [
            { "id": "m1", "name": "Shop API", "kind": "http" },
            { "id": "m2", "name": "Marketing site", "kind": "http" },
            { "id": "m3", "name": "Postgres primary", "kind": "tcp" },
            { "id": "m4", "name": "Checkout worker", "kind": "push" },
            { "id": "m5", "name": "api.example.com certificate", "kind": "certificate" }
        ],
        "groups": [ { "id": "g1", "name": "Storefront" }, { "id": "g2", "name": "Internal tools" } ],
        "tags": [ { "id": "t1", "name": "production", "color": "orange" }, { "id": "t2", "name": "customer-facing", "color": "blue" } ],
        "environments": [ { "id": "e1", "name": "Production", "color": "pink" }, { "id": "e2", "name": "Staging", "color": "cyan" } ],
        "samples": [
            { "id": "ev1", "type": "trigger.monitor_down", "monitor": { "id": "m1", "name": "Shop API" }, "occurred_at": "2026-12-07T08:12:00Z",
              "variables": { "monitor.name": "Shop API", "monitor.url": "https://shop.example.com/health", "monitor.group": "Storefront", "monitor.environment": "Production", "incident.started_at": "Dec 7, 08:12", "incident.down_for": "28 minutes", "check.message": "HTTP 502 Bad Gateway" } },
            { "id": "ev2", "type": "trigger.monitor_down", "monitor": { "id": "m3", "name": "Postgres primary" }, "occurred_at": "2026-12-06T22:01:00Z",
              "variables": { "monitor.name": "Postgres primary", "monitor.url": "db.internal:5432", "monitor.group": "Internal tools", "monitor.environment": "Production", "incident.started_at": "Dec 6, 22:01", "incident.down_for": "2 minutes", "check.message": "Connection refused" } },
            { "id": "ev3", "type": "trigger.certificate_expiring", "monitor": { "id": "m5", "name": "api.example.com certificate" }, "occurred_at": "2026-12-05T06:00:00Z",
              "variables": { "monitor.name": "api.example.com certificate", "certificate.host": "api.example.com", "certificate.expires_at": "Dec 19, 2026", "certificate.days_left": "14" } }
        ]
    })
}
