use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("installation", |table| {
            table.id();
            table.string("role").default("active");
            table.string("moved_to").nullable();
            table.timestamps();
        })
        .await
}
