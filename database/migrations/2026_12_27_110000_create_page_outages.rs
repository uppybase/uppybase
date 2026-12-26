use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("page_outages", |table| {
            table.uuid("id").primary();
            table.foreign_uuid("status_page_id").constrained().cascade_on_delete();
            table.timestamp("started_at");
            table.timestamp("resolved_at").nullable();
        })
        .await?;

    // What goes down while something else on the page is down belongs to the same outage.
    tx.query("CREATE UNIQUE INDEX page_outages_open_unique ON page_outages (status_page_id) WHERE resolved_at IS NULL")
        .statement()
        .await?;

    tx.schema()
        .create("page_outage_items", |table| {
            table.uuid("id").primary();
            table.foreign_uuid("page_outage_id").constrained().cascade_on_delete();
            table
                .foreign_uuid("monitor_id")
                .nullable()
                .constrained()
                .cascade_on_delete();
            table
                .foreign_uuid("service_id")
                .nullable()
                .constrained()
                .cascade_on_delete();
            table.timestamp("created_at");
            // Empty until subscribers got an email that says it is down.
            table.timestamp("told_at").nullable();
            table.timestamp("resolved_at").nullable();
            table.unique(["page_outage_id", "monitor_id"]);
            table.unique(["page_outage_id", "service_id"]);
        })
        .await
}
