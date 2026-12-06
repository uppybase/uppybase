use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("api_keys", |table| {
            table.uuid("user_id").nullable().change();
            table
                .foreign_uuid("created_by_id")
                .nullable()
                .references("users")
                .null_on_delete();
            table.string("access").default("write");
            table.timestamp("expires_at").nullable();
        })
        .await?;

    // Keys made before team keys existed stay personal, so they keep working exactly as before...
    tx.query("UPDATE api_keys SET created_by_id = user_id").statement().await?;

    Ok(())
}
