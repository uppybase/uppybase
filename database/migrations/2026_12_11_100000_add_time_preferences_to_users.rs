use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    // Without a time zone a person's own device decides, as it did before the choice existed.
    tx.schema()
        .alter("users", |table| {
            table.string("timezone").nullable();
            table.string("clock").default("auto");
        })
        .await
}
