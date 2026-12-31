use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    for table in ["monitors", "status_pages", "notification_channels"] {
        tx.schema()
            .alter(table, |table| {
                table.timestamp("pruned_at").nullable();
            })
            .await?;
    }

    Ok(())
}
