use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("installation", |table| {
            table.id();
            table.string("role").default("active");
            table.string("moved_to").nullable();
            table.timestamps();
        })
        .await?;

    // Made here, so the web server, worker and scheduler never each make their own on first start.
    tx.query("INSERT INTO installation (role, created_at, updated_at) VALUES ('active', now(), now())")
        .statement()
        .await?;

    Ok(())
}
