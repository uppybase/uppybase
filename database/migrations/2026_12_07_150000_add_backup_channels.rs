use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    // Deleting a channel only takes it away as the backup of others...
    tx.schema()
        .alter("notification_channels", |table| {
            table
                .foreign_uuid("backup_channel_id")
                .nullable()
                .references("notification_channels")
                .null_on_delete();
        })
        .await?;

    // A delivery to a backup channel points at the one that failed, and keeps its kind.
    tx.schema()
        .alter("alert_deliveries", |table| {
            table
                .foreign_uuid("backup_for_id")
                .nullable()
                .references("alert_deliveries")
                .null_on_delete();
        })
        .await
}
