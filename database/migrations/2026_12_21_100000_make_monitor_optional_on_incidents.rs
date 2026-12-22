use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("incidents", |table| {
            table.uuid("monitor_id").nullable().change();
        })
        .await
}
