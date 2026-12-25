use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("status_pages", |table| {
            table.boolean("subscriptions_enabled").default(false);
            table.boolean("outage_mails_enabled").default(false);
        })
        .await?;

    tx.schema()
        .create("page_subscribers", |table| {
            table.uuid("id").primary();
            table.foreign_uuid("status_page_id").constrained().cascade_on_delete();
            table.string("email");
            // Every email to this address carries it, so it cannot be kept as a hash...
            table.string("token").length(64).unique();
            table.timestamp("confirmed_at").nullable();
            table.timestamp("confirmation_sent_at").nullable();
            table.timestamps();
            table.unique(["status_page_id", "email"]);
        })
        .await
}
