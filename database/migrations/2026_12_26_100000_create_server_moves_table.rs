use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("server_moves", |table| {
            table.uuid("id").primary();
            table.string("status").length(16);
            // Encrypted, and emptied as soon as the move ends one way or the other...
            table.text("code").nullable();
            table.string("started_by").nullable();
            table.timestamp("expires_at");
            table.string("peer_address").nullable();
            table.string("new_address").nullable();
            table.integer("failed_attempts").default(0);
            table.timestamp("connected_at").nullable();
            table.timestamp("handed_over_at").nullable();
            table.timestamp("ended_at").nullable();
            table.timestamps();
        })
        .await
}
