use laravel::db::{self, Transaction};

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("check_rollups", |table| {
            table.foreign_uuid("monitor_id").constrained().cascade_on_delete();
            table.date("day");
            table.big_integer("checks");
            table.big_integer("failures");
            table.big_integer("response_count");
            table.big_integer("response_sum_ms");
            table.integer("min_response_ms").nullable();
            table.integer("max_response_ms").nullable();

            table.primary(["monitor_id", "day"]);
        })
        .await?;

    // Nothing has been pruned yet, so every existing day can be rolled up from complete raw results.
    db::query!(
        "INSERT INTO check_rollups
             (monitor_id, day, checks, failures, response_count, response_sum_ms, min_response_ms, max_response_ms)
         SELECT monitor_id,
                checked_at::date,
                count(*),
                count(*) FILTER (WHERE NOT up),
                count(response_time_ms),
                coalesce(sum(response_time_ms), 0),
                min(response_time_ms),
                max(response_time_ms)
         FROM check_results
         GROUP BY 1, 2"
    )
    .insert()
    .await?;

    Ok(())
}
