use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("page_services", |table| {
            table.uuid("id").primary();
            table.foreign_uuid("status_page_id").constrained().cascade_on_delete();
            table.foreign_uuid("service_id").constrained().cascade_on_delete();
            table.string("public_name").length(64).nullable();
            table.integer("position").default(0);

            table.unique(["status_page_id", "service_id"]);
            table.index(["service_id"]);
        })
        .await?;

    // Only the roles visitors may see. A role without a row here is hidden...
    tx.schema()
        .create("page_service_roles", |table| {
            table.uuid("id").primary();
            table.foreign_uuid("page_service_id").constrained().cascade_on_delete();
            table.foreign_uuid("service_role_id").constrained().cascade_on_delete();
            table.string("public_name").length(64).nullable();

            table.unique(["page_service_id", "service_role_id"]);
            table.index(["service_role_id"]);
        })
        .await
}
