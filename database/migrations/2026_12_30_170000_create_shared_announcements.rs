use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("shared_announcements", |table| {
            table.uuid("id").primary();
            table.string("title");
            table.text("body").nullable();
            table.string("level").default("info");
            // How many pages it was posted on. A page may delete its own copy, which nothing else would tell.
            table.integer("pages");
            table.timestamp("resolved_at").nullable();
            table.timestamps();

            table.index("created_at");
        })
        .await?;

    tx.schema()
        .alter("announcements", |table| {
            table
                .foreign_uuid("shared_announcement_id")
                .nullable()
                .constrained()
                .null_on_delete();
            table.index("shared_announcement_id");
        })
        .await
}
