use laravel::db::Transaction;
use laravel::db::AssertSqlSafe;

const NOTIFY: &str = r#""type":"action.notify","version":1,"config":{"targets":{"kind":"monitor_channels"},"message":null}"#;
const WAIT: &str = r#""type":"logic.wait_for_resolve","version":1,"config":{"timeout_seconds":7776000}"#;
const FOLLOW: &str = r#""type":"action.notify_alerted","version":1,"config":{"message":null}"#;
const REMIND: &str = r#""type":"action.remind","version":1,"config":{"targets":{"kind":"monitor_channels"},"interval_seconds":null,"max_times":null,"message":null}"#;
const DELAY: &str = r#""type":"logic.delay","version":1,"config":{"seconds":900}"#;

/// A step's id, what it is, and the way out of the step before it that leads here.
type Step = (&'static str, &'static str, &'static str);

const FLOWS: [(&str, &str, &str, &[Step]); 4] = [
    (
        "Service down alerts",
        "service.down",
        "trigger.service_down",
        &[("notify", NOTIFY, "next"), ("remind", REMIND, "next")],
    ),
    (
        "Service recovery alerts",
        "service.up",
        "trigger.service_up",
        &[("notify", NOTIFY, "next")],
    ),
    (
        "Service degraded",
        "service.degraded",
        "trigger.service_degraded",
        &[
            ("notify", NOTIFY, "next"),
            ("wait", WAIT, "next"),
            ("recovered", FOLLOW, "resolved"),
        ],
    ),
    (
        "Service at risk",
        "service.at_risk",
        "trigger.service_at_risk",
        &[
            ("delay", DELAY, "next"),
            ("notify", NOTIFY, "next"),
            ("wait", WAIT, "next"),
            ("recovered", FOLLOW, "resolved"),
        ],
    ),
];

// Every value in the statements is a constant of this file or an id made here, so they carry no outside input.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("flow_runs", |table| {
            table.uuid("service_id").nullable();
            table.index(["service_id", "status"]);
        })
        .await?;

    // Whoever turned the default alerts for monitors off routes alerts their own way, and should not be alerted past
    // it from one version to the next: for them these start turned off.
    let wants_defaults = "EXISTS (SELECT 1 FROM flow_triggers JOIN flows AS f ON f.id = flow_triggers.flow_id \
                          WHERE f.origin = 'default' AND flow_triggers.event_type = 'monitor.down')";

    for (name, event, trigger, steps) in FLOWS {
        let flow = laravel::str::uuid7();
        let version = laravel::str::uuid7();
        let trigger_row = laravel::str::uuid7();
        let graph = graph(trigger, steps);

        tx.query(AssertSqlSafe(format!(
            "INSERT INTO flows (id, name, enabled, origin, published_version_id, max_alerts_per_run, created_at, updated_at) \
             SELECT '{flow}', '{name}', {wants_defaults}, 'default', '{version}', NULL, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP"
        )))
        .statement()
        .await?;

        tx.query(AssertSqlSafe(format!(
            "INSERT INTO flow_versions (id, flow_id, number, graph, graph_schema, stop_on_resolve, published_at, created_at) \
             VALUES ('{version}', '{flow}', 1, '{graph}', 1, true, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)"
        )))
        .statement()
        .await?;

        tx.query(AssertSqlSafe(format!(
            "INSERT INTO flow_triggers (id, flow_id, flow_version_id, node_id, event_type, scope_kind) \
             SELECT '{trigger_row}', '{flow}', '{version}', 'trigger', '{event}', 'all' WHERE {wants_defaults}"
        )))
        .statement()
        .await?;
    }

    Ok(())
}

fn graph(trigger: &str, steps: &[Step]) -> String {
    let mut nodes = vec![format!(
        r#"{{"id":"trigger","type":"{trigger}","version":1,"config":{{"scope":{{"kind":"all"}}}},"position":{{"x":0.0,"y":0.0}}}}"#
    )];
    let mut edges = Vec::new();
    let mut before = "trigger";

    for (index, (id, step, handle)) in steps.iter().enumerate() {
        let x = (index + 1) * 320;

        nodes.push(format!(r#"{{"id":"{id}",{step},"position":{{"x":{x}.0,"y":0.0}}}}"#));
        edges.push(format!(
            r#"{{"id":"{before}.{handle}-{id}","source":"{before}","source_handle":"{handle}","target":"{id}"}}"#
        ));
        before = id;
    }

    format!(
        r#"{{"schema":1,"nodes":[{}],"edges":[{}]}}"#,
        nodes.join(","),
        edges.join(",")
    )
}
