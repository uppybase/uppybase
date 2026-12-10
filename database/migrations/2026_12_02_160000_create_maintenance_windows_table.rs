use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("maintenance_windows", |table| {
            table.uuid("id").primary();
            table.string("title");
            table.text("description").nullable();
            table.timestamp("starts_at");
            table.timestamp("ends_at");
            table.boolean("all_monitors").default(false);
            table.jsonb("recurrence").nullable();
            table.timestamps();

            table.index(["ends_at", "starts_at"]);
        })
        .await?;

    tx.schema()
        .create("maintenance_window_monitor", |table| {
            table.foreign_uuid("maintenance_window_id").constrained().cascade_on_delete();
            table.foreign_uuid("monitor_id").constrained().cascade_on_delete();

            table.unique(["maintenance_window_id", "monitor_id"]);
        })
        .await
}
