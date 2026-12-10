use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("tags", |table| {
            table.uuid("id").primary();
            table.string("name").length(32).unique();
            table.string("color").default("blue");
        })
        .await?;

    tx.schema()
        .create("monitor_tag", |table| {
            table.foreign_uuid("monitor_id").constrained().cascade_on_delete();
            table.foreign_uuid("tag_id").constrained().cascade_on_delete();

            table.unique(["monitor_id", "tag_id"]);
        })
        .await?;

    tx.schema()
        .create("monitor_notification_channel", |table| {
            table.foreign_uuid("monitor_id").constrained().cascade_on_delete();
            table
                .foreign_uuid("notification_channel_id")
                .constrained()
                .cascade_on_delete();

            table.unique(["monitor_id", "notification_channel_id"]);
        })
        .await
}
