use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("services", |table| {
            table.uuid("id").primary();
            table.string("name").length(64).unique();
            // Deleting a group only clears it from its services, as it does for its monitors...
            table
                .foreign_uuid("group_id")
                .nullable()
                .references("monitor_groups")
                .null_on_delete();
            table.timestamps();
        })
        .await?;

    tx.schema()
        .create("service_roles", |table| {
            table.uuid("id").primary();
            table.foreign_uuid("service_id").constrained().cascade_on_delete();
            table.string("kind").length(32);
            table.string("name").length(64);
            table.string("impact").length(16);
            table.string("requirement").length(16);
            table.integer("min_up").nullable();
            table.boolean("external").default(false);
            table.integer("position").default(0);

            table.index(["service_id", "position"]);
        })
        .await?;

    tx.schema()
        .create("service_role_members", |table| {
            table.uuid("id").primary();
            table.foreign_uuid("service_role_id").constrained().cascade_on_delete();
            table.foreign_uuid("monitor_id").constrained().cascade_on_delete();
            table.boolean("is_primary").default(false);

            table.unique(["service_role_id", "monitor_id"]);
            table.index(["monitor_id"]);
        })
        .await
}
