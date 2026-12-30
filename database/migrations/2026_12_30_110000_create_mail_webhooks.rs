use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("mail_webhooks", |table| {
            table.uuid("id").primary();
            table.string("provider").length(16).unique();
            // Encrypted at rest.
            table.text("secret");
            table.timestamp("last_received_at").nullable();
            table.timestamps();
        })
        .await
}
