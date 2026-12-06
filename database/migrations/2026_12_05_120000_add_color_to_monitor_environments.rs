use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("monitor_environments", |table| {
            table.string("color").default("slate");
        })
        .await?;

    // The usual names start out with the color a new environment of that name would get.
    tx.query(
        "UPDATE monitor_environments SET color = CASE LOWER(name) \
            WHEN 'production' THEN 'indigo' \
            WHEN 'staging' THEN 'orange' \
            WHEN 'development' THEN 'cyan' \
            WHEN 'testing' THEN 'pink' \
            ELSE color END",
    )
    .statement()
    .await?;

    Ok(())
}
