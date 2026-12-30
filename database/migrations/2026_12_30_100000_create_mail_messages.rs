use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("mail_messages", |table| {
            // Also the reference every attempt at the email carries to a provider that takes one.
            table.uuid("id").primary();
            table.string("kind").length(32);
            table.string("provider").length(16);
            table.text("provider_id").nullable();
            // Emptied when a subscriber leaves, whose address then stays nowhere.
            table.text("recipient").nullable();
            table.text("subject");
            table.string("status").length(16);
            table.text("error").nullable();
            table.integer("attempts");
            table
                .foreign_uuid("alert_delivery_id")
                .nullable()
                .references("alert_deliveries")
                .null_on_delete();
            table
                .foreign_uuid("page_mail_delivery_id")
                .nullable()
                .references("page_mail_deliveries")
                .null_on_delete();
            table.timestamp("created_at");
            table.timestamp("last_attempt_at");
            table.timestamp("sent_at").nullable();
            table.timestamp("delivered_at").nullable();
            table.timestamp("failed_at").nullable();
            table.index("created_at");
            table.index(["status", "created_at"]);
            table.index(["provider", "provider_id"]);
            table.index("alert_delivery_id");
            table.index("page_mail_delivery_id");
        })
        .await
}
