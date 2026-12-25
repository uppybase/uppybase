use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("page_mails", |table| {
            table.uuid("id").primary();
            table.foreign_uuid("status_page_id").constrained().cascade_on_delete();
            table.string("kind").length(16);
            table.text("subject");
            table.text("body").nullable();
            // The monitors and services it names, so a name that left the page stops going out.
            table.jsonb("names").nullable();
            // What it was about, so what is taken back stops going out...
            table
                .foreign_uuid("announcement_id")
                .nullable()
                .constrained()
                .null_on_delete();
            table
                .foreign_uuid("incident_message_id")
                .nullable()
                .constrained()
                .null_on_delete();
            table.integer("recipients");
            table.timestamp("created_at");
            table.index(["status_page_id", "created_at"]);
        })
        .await?;

    tx.schema()
        .create("page_mail_deliveries", |table| {
            table.uuid("id").primary();
            table.foreign_uuid("page_mail_id").references("page_mails").cascade_on_delete();
            // Emptied when they unsubscribe, so the numbers of what was sent stay right.
            table
                .foreign_uuid("page_subscriber_id")
                .nullable()
                .constrained()
                .null_on_delete();
            table.string("status").length(16);
            table.timestamp("created_at");
            table.timestamp("queued_at").nullable();
            table.unique(["page_mail_id", "page_subscriber_id"]);
            table.index(["status", "created_at"]);
            table.index("queued_at");
            table.index("page_subscriber_id");
        })
        .await
}
