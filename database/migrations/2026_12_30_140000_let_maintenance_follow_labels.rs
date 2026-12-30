use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("maintenance_windows", |table| {
            // Holds ids, not foreign keys: a deleted tag must go on matching nothing, instead of leaving the selector
            // with one condition less.
            table.jsonb("selector").nullable();
            table.foreign_uuid("api_key_id").nullable().constrained().null_on_delete();
        })
        .await
}
