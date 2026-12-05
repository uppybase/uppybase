use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("backups", |table| {
            table.uuid("id").primary();
            table.string("destination");
            table.string("status");
            table.string("path");
            table.big_integer("size_bytes").nullable();
            table.text("error").nullable();
            table.timestamp("started_at").nullable();
            table.timestamp("finished_at").nullable();
            table.timestamps();

            table.index(["destination", "created_at"]);
        })
        .await?;

    tx.schema()
        .create("backup_settings", |table| {
            table.id();
            table.string("frequency").default("off");
            table.string("run_at").length(5).default("02:00");
            table.string("weekday").default("monday");
            table.string("timezone").default("UTC");
            table.integer("keep").default(7);
            table.boolean("local_enabled").default(true);
            table.text("s3").nullable();
            table.timestamp("scheduled_through").nullable();
            table.timestamps();
        })
        .await
}
