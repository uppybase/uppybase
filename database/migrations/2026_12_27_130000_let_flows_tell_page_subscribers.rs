use laravel::db::{AssertSqlSafe, Transaction};

const FLOWS: [(&str, &str, &str); 2] = [
    ("Email subscribers about outages", "monitor.down", "trigger.monitor_down"),
    (
        "Email subscribers about service outages",
        "service.down",
        "trigger.service_down",
    ),
];

// Every value in the statements is a constant of this file or an id made here, so they carry no outside input.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    for (name, event, trigger) in FLOWS {
        let flow = laravel::str::uuid7();
        let version = laravel::str::uuid7();
        let trigger_row = laravel::str::uuid7();
        let graph = graph(trigger);

        // They start turned on for everyone: nothing is emailed until a status page asks for it.
        tx.query(AssertSqlSafe(format!(
            "INSERT INTO flows (id, name, enabled, origin, published_version_id, max_alerts_per_run, created_at, updated_at) \
             VALUES ('{flow}', '{name}', true, 'default', '{version}', NULL, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)"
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
             VALUES ('{trigger_row}', '{flow}', '{version}', 'trigger', '{event}', 'all')"
        )))
        .statement()
        .await?;
    }

    Ok(())
}

/// Wait five minutes, then tell them. A recovery in between ends the run.
fn graph(trigger: &str) -> String {
    format!(
        r#"{{"schema":1,"nodes":[
            {{"id":"trigger","type":"{trigger}","version":1,"config":{{"scope":{{"kind":"all"}}}},"position":{{"x":0.0,"y":0.0}}}},
            {{"id":"delay","type":"logic.delay","version":1,"config":{{"seconds":300}},"position":{{"x":320.0,"y":0.0}}}},
            {{"id":"subscribers","type":"action.notify_subscribers","version":1,"config":{{}},"position":{{"x":640.0,"y":0.0}}}}
        ],"edges":[
            {{"id":"trigger.next-delay","source":"trigger","source_handle":"next","target":"delay"}},
            {{"id":"delay.next-subscribers","source":"delay","source_handle":"next","target":"subscribers"}}
        ]}}"#
    )
}
