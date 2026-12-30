use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    for table in [
        "monitors",
        "services",
        "status_pages",
        "notification_channels",
        "maintenance_windows",
    ] {
        tx.schema()
            .alter(table, |table| {
                table.string("key").length(128).nullable().unique();
                table.jsonb("managed_by").nullable();
            })
            .await?;
    }

    tx.schema()
        .alter("maintenance_windows", |table| {
            table.timestamp("planned_ends_at").nullable();
        })
        .await
}
