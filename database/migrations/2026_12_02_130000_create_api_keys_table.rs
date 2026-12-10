use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("api_keys", |table| {
            table.uuid("id").primary();
            table.foreign_uuid("user_id").constrained().cascade_on_delete();
            table.string("name");
            table.string("token_hash").length(64).unique();
            table.string("token_prefix").length(16);
            table.timestamp("last_used_at").nullable();
            table.timestamps();
        })
        .await
}
