use laravel::db::{self, Transaction};

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("incidents", |table| {
            table.foreign_uuid("service_id").nullable().constrained().cascade_on_delete();
            // A monitor's incident outlives the service incident it was part of...
            table
                .foreign_uuid("parent_incident_id")
                .nullable()
                .references("incidents")
                .null_on_delete();

            table.index(["service_id", "started_at"]);
            table.index(["parent_incident_id"]);
        })
        .await?;

    tx.schema()
        .alter("services", |table| {
            // What happened to a service before this migration was never recorded, so its uptime starts here...
            table
                .timestamp("measured_since")
                .default(db::raw!("timezone('utc', now())"));
            table.string("recorded_status").length(16).nullable();
        })
        .await?;

    tx.schema()
        .create("affected_services", |table| {
            table.uuid("id").primary();
            // Kept without its incident when the service that caused it is deleted, as it still counts for uptime...
            table
                .foreign_uuid("incident_id")
                .nullable()
                .constrained()
                .null_on_delete();
            table.foreign_uuid("service_id").constrained().cascade_on_delete();
            table.string("status").length(16);
            table.timestamp("started_at");
            table.timestamp("ended_at").nullable();

            table.index(["service_id", "started_at"]);
            table.index(["incident_id"]);
        })
        .await
}
