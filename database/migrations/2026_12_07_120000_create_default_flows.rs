use laravel::db::AnyTransaction;
use laravel::db::sqlx::AssertSqlSafe;

// What monitors did before automations, as flows: tell the channels set on the monitor when it goes
// down, remind them at the monitor's own interval, tell them when it recovers, and the same for a
// certificate that runs out or was renewed. The graphs are written out here because a migration
// must keep meaning what it meant the day it ran.
const FLOWS: [(&str, &str, &str, &str); 4] = [
    (
        "Down alerts",
        "monitor.down",
        "trigger.monitor_down",
        r#",{"id":"remind","type":"action.remind","version":1,"config":{"targets":{"kind":"monitor_channels"},"interval_seconds":null,"max_times":null,"message":null},"position":{"x":640.0,"y":0.0}}],"edges":[{"id":"trigger.next-notify","source":"trigger","source_handle":"next","target":"notify"},{"id":"notify.next-remind","source":"notify","source_handle":"next","target":"remind"}]}"#,
    ),
    ("Recovery alerts", "monitor.up", "trigger.monitor_up", ONLY_NOTIFY),
    (
        "Certificate expiring",
        "certificate.expiring",
        "trigger.certificate_expiring",
        ONLY_NOTIFY,
    ),
    (
        "Certificate renewed",
        "certificate.renewed",
        "trigger.certificate_renewed",
        ONLY_NOTIFY,
    ),
];

const ONLY_NOTIFY: &str =
    r#"],"edges":[{"id":"trigger.next-notify","source":"trigger","source_handle":"next","target":"notify"}]}"#;

// Every value below is a constant of this file or an id made here, so the statements carry no outside input.
pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    for (name, event, trigger, rest) in FLOWS {
        let flow = laravel::str::uuid7();
        let version = laravel::str::uuid7();
        let trigger_row = laravel::str::uuid7();
        let graph = format!(
            r#"{{"schema":1,"nodes":[{{"id":"trigger","type":"{trigger}","version":1,"config":{{"scope":{{"kind":"all"}}}},"position":{{"x":0.0,"y":0.0}}}},{{"id":"notify","type":"action.notify","version":1,"config":{{"targets":{{"kind":"monitor_channels"}},"message":null}},"position":{{"x":320.0,"y":0.0}}}}{rest}"#
        );

        tx.query(AssertSqlSafe(format!(
            "INSERT INTO flows (id, name, enabled, stop_on_resolve, origin, published_version_id, created_at, updated_at) \
             VALUES ('{flow}', '{name}', true, true, 'default', '{version}', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)"
        )))
        .statement()
        .await?;

        tx.query(AssertSqlSafe(format!(
            "INSERT INTO flow_versions (id, flow_id, number, graph, graph_schema, published_at, created_at) \
             VALUES ('{version}', '{flow}', 1, '{graph}', 1, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)"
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
