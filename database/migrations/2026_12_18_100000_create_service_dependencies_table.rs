use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("service_dependencies", |table| {
            table.uuid("id").primary();
            table.foreign_uuid("service_id").constrained().cascade_on_delete();
            table
                .foreign_uuid("depends_on_service_id")
                .references("services")
                .cascade_on_delete();
            table.string("impact").length(16);

            table.unique(["service_id", "depends_on_service_id"]);
            table.index(["depends_on_service_id"]);
        })
        .await
}
