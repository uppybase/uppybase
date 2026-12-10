use laravel::db::Transaction;

// Since laravel-rust 0.3 a new installation's jobs table is indexed on (queue, id), which is what the
// worker's ordered polling reads. Installations made before that have the index on queue alone. Both
// statements are conditional, so this leaves either kind with the same single index.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.query("CREATE INDEX IF NOT EXISTS jobs_queue_id_index ON jobs (queue, id)")
        .statement()
        .await?;
    tx.query("DROP INDEX IF EXISTS jobs_queue_index").statement().await?;

    Ok(())
}
