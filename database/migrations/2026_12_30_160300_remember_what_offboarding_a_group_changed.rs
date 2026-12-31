use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("group_offboardings", |table| {
            table.uuid("id").primary();
            table
                .foreign_uuid("group_id")
                .unique()
                .references("monitor_groups")
                .cascade_on_delete();
            // Ids, not foreign keys: they say what this changed, also of a monitor that is gone by now.
            table.jsonb("monitor_ids");
            table.jsonb("status_page_ids");
            table.string("started_by").nullable();
            table.timestamps();
        })
        .await
}
