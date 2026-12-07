use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("alert_deliveries", |table| {
            table.uuid("id").primary();
            table.foreign_uuid("incident_id").constrained().cascade_on_delete();
            // The name and kind are kept so the record still reads right after the channel is deleted.
            table
                .foreign_uuid("notification_channel_id")
                .nullable()
                .constrained()
                .null_on_delete();
            table.string("channel_name");
            table.string("channel_kind");
            table.string("event");
            table.text("error").nullable();
            table.timestamp("created_at");

            table.index(["incident_id", "created_at"]);
        })
        .await
}
