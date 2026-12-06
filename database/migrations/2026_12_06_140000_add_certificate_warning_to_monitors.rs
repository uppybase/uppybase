use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("monitors", |table| {
            table.integer("certificate_warning_days").nullable();
            table.timestamp("certificate_warned_at").nullable();
        })
        .await
}
