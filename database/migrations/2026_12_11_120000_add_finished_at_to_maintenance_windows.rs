use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("maintenance_windows", |table| {
            table.timestamp("finished_at").nullable();
        })
        .await
}
