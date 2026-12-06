use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("check_results", |table| {
            table.integer("status_code").nullable();
            table.integer("dns_ms").nullable();
            table.integer("connect_ms").nullable();
            table.integer("tls_ms").nullable();
            table.boolean("degraded").default(false);
        })
        .await?;

    tx.schema()
        .alter("monitors", |table| {
            table.integer("degraded_after_ms").nullable();
            table.boolean("degraded").default(false);
            table.timestamp("certificate_expires_at").nullable();
        })
        .await
}
