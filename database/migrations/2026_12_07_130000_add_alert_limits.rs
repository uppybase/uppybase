use laravel::db::AnyTransaction;
use laravel::db::sqlx::AssertSqlSafe;

// The defaults are the limits every installation starts with, existing ones included: 300 alerts an
// hour in all, 30 per 10 minutes on a channel, 50 per run, 200 runs of a flow per hour, 3 attempts.
pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("alerting_settings", |table| {
            table.uuid("id").primary();
            table.uuid("team_id").nullable();
            table.integer("max_alerts_per_hour").nullable().default(300);
            table.timestamp("tripped_at").nullable();
            table.timestamps();
        })
        .await?;

    // The id is made here and nothing else goes into the statement.
    tx.query(AssertSqlSafe(format!(
        "INSERT INTO alerting_settings (id, max_alerts_per_hour, created_at, updated_at) \
         VALUES ('{}', 300, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)",
        laravel::str::uuid7()
    )))
    .statement()
    .await?;

    tx.schema()
        .alter("notification_channels", |table| {
            table.integer("rate_limit_count").nullable().default(30);
            table.integer("rate_limit_window_seconds").default(600);
            table.small_integer("retry_attempts").default(3);
        })
        .await?;

    tx.schema()
        .alter("flows", |table| {
            table.integer("max_alerts_per_run").nullable().default(50);
            table.integer("max_runs_per_hour").nullable().default(200);
        })
        .await?;

    // The default flows stand in for what monitors did before automations, which reminded for as long
    // as an outage lasted; the install and channel limits still bound them.
    tx.query("UPDATE flows SET max_alerts_per_run = NULL WHERE origin = 'default'")
        .statement()
        .await?;

    tx.schema()
        .alter("alert_deliveries", |table| {
            table.string("held_by").nullable();
        })
        .await?;

    tx.query("UPDATE alert_deliveries SET status = 'held', held_by = 'channel_limit' WHERE status = 'suppressed'")
        .statement()
        .await?;

    // One summary of what was held back is owed per channel at a time. `pending` is true until it
    // is sent and NULL after, so the unique index allows one open row and any number of closed ones.
    tx.schema()
        .create("alert_summaries", |table| {
            table.uuid("id").primary();
            table.uuid("team_id").nullable();
            table
                .foreign_uuid("notification_channel_id")
                .constrained()
                .cascade_on_delete();
            table.timestamp("starts_at");
            table.timestamp("due_at");
            table.boolean("pending").nullable();
            table.timestamp("sent_at").nullable();

            table.unique(["notification_channel_id", "pending"]);
            table.index(["pending", "due_at"]);
        })
        .await
}
