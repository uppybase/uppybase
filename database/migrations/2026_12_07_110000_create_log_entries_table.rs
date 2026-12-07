use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("log_entries", |table| {
            table.uuid("id").primary();
            table.string("level");
            table.string("category");
            table.string("event");
            // Who did it and what it was about are copied, not referenced, so an entry outlives both.
            table.string("actor_kind");
            table.uuid("actor_id").nullable();
            table.string("actor_name").nullable();
            table.string("subject_kind").nullable();
            table.uuid("subject_id").nullable();
            table.string("subject_name").nullable();
            table.string("ip").nullable();
            table.jsonb("context");
            table.timestamp("created_at");

            table.index(["created_at", "id"]);
            table.index(["category", "created_at"]);
            table.index(["subject_kind", "subject_id", "created_at"]);
        })
        .await
}
