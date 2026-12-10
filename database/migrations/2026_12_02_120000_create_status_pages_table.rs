use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("status_pages", |table| {
            table.uuid("id").primary();
            table.string("name");
            table.string("slug").unique();
            table.text("description").nullable();
            table.boolean("published").default(true);
            table.string("custom_domain").nullable().unique();
            table.text("logo_url").nullable();
            table.string("theme").default("auto");
            table.text("footer_text").nullable();
            table.timestamps();
        })
        .await?;

    tx.schema()
        .create("announcements", |table| {
            table.uuid("id").primary();
            table.foreign_uuid("status_page_id").constrained().cascade_on_delete();
            table.string("title");
            table.text("body").nullable();
            table.string("level").default("info");
            table.timestamp("resolved_at").nullable();
            table.timestamps();

            table.index(["status_page_id", "resolved_at"]);
        })
        .await?;

    tx.schema()
        .create("monitor_status_page", |table| {
            table.foreign_uuid("status_page_id").constrained().cascade_on_delete();
            table.foreign_uuid("monitor_id").constrained().cascade_on_delete();
            table.integer("position").default(0);

            table.unique(["status_page_id", "monitor_id"]);
        })
        .await
}
