use laravel::db::Transaction;

// Deleting a monitor looks for its rows here. Their unique indexes start with the page or the window, so each monitor
// read the whole table.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    for table in ["monitor_status_page", "maintenance_window_monitor", "page_outage_items"] {
        tx.schema()
            .alter(table, |table| {
                table.index("monitor_id");
            })
            .await?;
    }

    Ok(())
}
