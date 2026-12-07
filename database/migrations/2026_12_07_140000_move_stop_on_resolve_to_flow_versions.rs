use laravel::db::AnyTransaction;

// Whether a run stops when its incident resolves is part of how a flow behaves, like its graph: it
// is drafted, published, and pinned by the runs under way. Every version starts with what its flow said.
pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("flow_versions", |table| {
            table.boolean("stop_on_resolve").default(true);
        })
        .await?;

    tx.query(
        "UPDATE flow_versions SET stop_on_resolve = flows.stop_on_resolve \
         FROM flows WHERE flows.id = flow_versions.flow_id",
    )
    .statement()
    .await?;

    tx.schema()
        .alter("flows", |table| {
            table.drop_column("stop_on_resolve");
        })
        .await
}
