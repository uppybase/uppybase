use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("incidents", |table| {
            table.string("reported_as").length(16).nullable();
            table.string("reported_by").nullable();
        })
        .await?;

    tx.schema()
        .alter("services", |table| {
            table.string("reported_status").length(16).nullable();
        })
        .await?;

    tx.schema()
        .create("incident_messages", |table| {
            table.uuid("id").primary();
            table.foreign_uuid("incident_id").constrained().cascade_on_delete();
            // A name and not a user, so it still says who after that person or key is gone...
            table.string("author").nullable();
            table.text("body");
            table.boolean("is_public").default(false);
            table.timestamp("posted_at");

            table.index(["incident_id", "posted_at"]);
        })
        .await
}
