use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("monitor_groups", |table| {
            table.uuid("id").primary();
            table.string("name").length(64).unique();
        })
        .await?;

    tx.schema()
        .create("monitor_environments", |table| {
            table.uuid("id").primary();
            table.string("name").length(32).unique();
        })
        .await?;

    tx.schema()
        .create("monitors", |table| {
            table.uuid("id").primary();
            table.string("name");
            // Deleting a group or an environment only clears it from its monitors...
            table
                .foreign_uuid("group_id")
                .nullable()
                .references("monitor_groups")
                .null_on_delete();
            table
                .foreign_uuid("environment_id")
                .nullable()
                .references("monitor_environments")
                .null_on_delete();
            table.text("probe");
            table.integer("interval_seconds").default(60);
            table.integer("timeout_seconds").default(10);
            table.integer("retries").default(0);
            table.integer("retry_interval_seconds").nullable();
            table.integer("reminder_minutes").nullable();
            table.boolean("inverted").default(false);
            table.boolean("paused").default(false);
            table.string("status").default("pending");
            table.integer("consecutive_failures").default(0);
            table.string("push_token").nullable().unique();
            table.timestamp("next_check_at").use_current();
            table.timestamp("last_checked_at").nullable();
            table.timestamp("status_changed_at").nullable();
            table.boolean("alert_all_channels").default(true);
            table.timestamps();

            table.index(["paused", "next_check_at"]);
        })
        .await?;

    tx.schema()
        .create("check_results", |table| {
            table.uuid("id").primary();
            table.foreign_uuid("monitor_id").constrained().cascade_on_delete();
            table.boolean("up");
            table.integer("response_time_ms").nullable();
            table.text("message").nullable();
            table.text("response").nullable();
            table.timestamp("checked_at");

            table.index(["monitor_id", "checked_at"]);
        })
        .await
}
