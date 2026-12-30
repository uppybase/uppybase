use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("mail_settings", |table| {
            table.string("reply_to").nullable();
        })
        .await
}
