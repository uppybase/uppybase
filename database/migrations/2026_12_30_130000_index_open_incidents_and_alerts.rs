use laravel::db::Transaction;

// Open incidents and services being dragged along are looked up every few seconds, among all there ever were. The alerts
// of the last hour are counted before each one that is sent, and the runs of a monitor are stopped when it is deleted.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.query("CREATE INDEX incidents_open_index ON incidents (started_at) WHERE resolved_at IS NULL")
        .statement()
        .await?;
    tx.query("CREATE INDEX affected_services_open_index ON affected_services (incident_id) WHERE ended_at IS NULL")
        .statement()
        .await?;

    tx.schema()
        .alter("alert_deliveries", |table| {
            table.index("created_at");
        })
        .await?;

    tx.schema()
        .alter("flow_runs", |table| {
            table.index(["monitor_id", "status"]);
        })
        .await
}
