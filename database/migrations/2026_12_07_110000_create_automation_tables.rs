use laravel::db::AnyTransaction;

// team_id has no foreign key anywhere here: teams come later, and history must outlive what it points at.
pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("events", |table| {
            table.uuid("id").primary();
            table.uuid("team_id").nullable();
            table.string("type");
            table.small_integer("version").default(1);
            table.string("subject_type");
            table.uuid("subject_id").nullable();
            table.uuid("monitor_id").nullable();
            table.uuid("incident_id").nullable();
            table.string("actor_type").default("system");
            table.uuid("actor_id").nullable();
            table.jsonb("payload");
            table.timestamp("occurred_at");

            table.index(["type", "occurred_at"]);
            table.index(["monitor_id", "occurred_at"]);
            table.index(["subject_type", "subject_id", "occurred_at"]);
            table.index("incident_id");
        })
        .await?;

    tx.schema()
        .create("flows", |table| {
            table.uuid("id").primary();
            table.uuid("team_id").nullable();
            table.string("name");
            table.text("description").nullable();
            table.boolean("enabled").default(false);
            table.boolean("stop_on_resolve").default(true);
            table.string("origin").default("custom");
            table.string("template_key").nullable();
            table.jsonb("rule").nullable();
            table.uuid("published_version_id").nullable();
            table.uuid("created_by").nullable();
            table.uuid("updated_by").nullable();
            table.timestamps();
            table.timestamp("archived_at").nullable();
        })
        .await?;

    tx.schema()
        .create("flow_versions", |table| {
            table.uuid("id").primary();
            table.foreign_uuid("flow_id").constrained().cascade_on_delete();
            table.integer("number");
            table.jsonb("graph");
            table.small_integer("graph_schema").default(1);
            table.timestamp("published_at").nullable();
            table.uuid("published_by").nullable();
            table.uuid("created_by").nullable();
            table.timestamp("created_at");

            table.unique(["flow_id", "number"]);
        })
        .await?;

    tx.schema()
        .create("flow_triggers", |table| {
            table.uuid("id").primary();
            table.uuid("team_id").nullable();
            table.foreign_uuid("flow_id").constrained().cascade_on_delete();
            table
                .foreign_uuid("flow_version_id")
                .constrained()
                .cascade_on_delete();
            table.string("node_id");
            table.string("event_type");
            table.string("scope_kind");
            table.uuid("scope_id").nullable();

            table.index(["event_type", "scope_kind", "scope_id"]);
        })
        .await?;

    tx.schema()
        .create("flow_runs", |table| {
            table.uuid("id").primary();
            table.uuid("team_id").nullable();
            table.foreign_uuid("flow_id").constrained().cascade_on_delete();
            table
                .foreign_uuid("flow_version_id")
                .constrained()
                .cascade_on_delete();
            table.uuid("event_id");
            table.uuid("monitor_id").nullable();
            table.uuid("incident_id").nullable();
            table.string("dedupe_key").unique();
            table.string("mode").default("live");
            table.string("status").default("running");
            table.string("reason").nullable();
            table.string("waiting_for").nullable();
            table.uuid("workflow_run_id").nullable();
            table.timestamp("started_at");
            table.timestamp("finished_at").nullable();
            table.text("error").nullable();

            table.index(["flow_id", "started_at"]);
            table.index(["incident_id", "status"]);
        })
        .await?;

    tx.schema()
        .create("flow_run_steps", |table| {
            table.uuid("id").primary();
            table.foreign_uuid("flow_run_id").constrained().cascade_on_delete();
            table.string("node_id");
            // The durable step's name; a node that repeats, such as a reminder, has one row per step.
            table.string("step");
            table.string("status");
            table.string("handle").nullable();
            table.jsonb("output").nullable();
            table.text("error").nullable();
            table.timestamp("started_at");
            table.timestamp("finished_at").nullable();

            table.unique(["flow_run_id", "step"]);
        })
        .await?;

    // The incident timeline already keeps a row per alert; flows add what sent it, what kind of alert
    // it was and where it stands, and alerts that belong to no incident, such as summaries.
    tx.schema()
        .alter("alert_deliveries", |table| {
            table.uuid("team_id").nullable();
            table.uuid("flow_run_id").nullable();
            table.string("node_id").nullable();
            table.uuid("incident_id").nullable().change();
            table.string("kind").default("alert");
            table.string("status").default("sent");

            table.index(["notification_channel_id", "created_at"]);
            table.index("flow_run_id");
        })
        .await?;

    tx.query(
        "UPDATE alert_deliveries SET \
         kind = CASE event WHEN 'monitor.still_down' THEN 'reminder' WHEN 'monitor.up' THEN 'recovery' ELSE 'alert' END, \
         status = CASE WHEN error IS NULL THEN 'sent' ELSE 'failed' END",
    )
    .statement()
    .await?;

    Ok(())
}
