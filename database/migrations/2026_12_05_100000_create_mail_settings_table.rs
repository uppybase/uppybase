use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("mail_settings", |table| {
            table.uuid("id").primary();
            table.string("from_address");
            table.string("from_name");
            table.text("config");
            table.timestamps();
        })
        .await
}
