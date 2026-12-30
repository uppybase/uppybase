use laravel::db;
use laravel::model::{create, update};
use laravel::str::Uuid;
use laravel::workflow;

use crate::automations::graph::{GRAPH_SCHEMA, Graph};
use crate::automations::options::References;
use crate::automations::rules::RuleForm;
use crate::automations::validation::{self, GraphIssue};
use crate::automations::{runtime, scope};
use crate::models::{Flow, FlowOrigin, FlowRun, FlowTrigger, FlowVersion, RunMode, RunStatus};

/// What a new flow starts as.
pub struct NewFlow {
    pub name: String,
    pub graph: Graph,
    pub origin: FlowOrigin,
    pub template_key: Option<String>,
    pub created_by: Option<Uuid>,
}

/// Creates a flow with its graph as the first draft. It does nothing until that draft is published.
pub async fn create(new: NewFlow) -> laravel::Result<Flow> {
    db::transaction(async |_| {
        let flow = create!(Flow {
            team_id: scope::team_id(),
            name: new.name,
            origin: new.origin,
            template_key: new.template_key,
            created_by: new.created_by,
            updated_by: new.created_by,
        })
        .await?;

        create!(FlowVersion {
            flow_id: flow.id,
            number: 1,
            graph: new.graph,
            graph_schema: GRAPH_SCHEMA,
            created_by: new.created_by,
            created_at: laravel::now(),
        })
        .await?;

        Ok(flow)
    })
    .await
}

pub async fn published(flow: &Flow) -> laravel::Result<Option<FlowVersion>> {
    match flow.published_version_id {
        Some(id) => FlowVersion::find(id).await,
        None => Ok(None),
    }
}

/// The version the editor saves to, copied from the published one when there is none.
pub async fn draft(flow: &Flow, user: Option<Uuid>) -> laravel::Result<FlowVersion> {
    let existing = flow
        .versions()
        .filter(FlowVersion::published_at.is_null())
        .first()
        .await?;

    if let Some(draft) = existing {
        return Ok(draft);
    }

    let (graph, stop_on_resolve) = published(flow).await?.map_or_else(
        || (Graph::default(), true),
        |version| (version.graph, version.stop_on_resolve),
    );
    let latest = flow.versions().max(FlowVersion::number).await?.unwrap_or(0);

    create!(FlowVersion {
        flow_id: flow.id,
        number: latest + 1,
        graph,
        graph_schema: GRAPH_SCHEMA,
        stop_on_resolve,
        created_by: user,
        created_at: laravel::now(),
    })
    .await
}

/// What the editor saves, as often as it likes. The graph and whether runs stop on a resolve wait
/// in the draft to be published; the rest, the limits included, holds from the moment it is saved.
pub struct DraftChanges {
    pub name: String,
    pub description: Option<String>,
    pub stop_on_resolve: bool,
    pub graph: Graph,
    /// `None` keeps the limit as it is; `Some(None)` takes it away.
    pub max_alerts_per_run: Option<Option<i32>>,
    pub max_runs_per_hour: Option<Option<i32>>,
}

/// Saves the draft as it is, problems included; they only stand in the way of publishing.
pub async fn save_draft(flow: &mut Flow, changes: DraftChanges, user: Option<Uuid>) -> laravel::Result<FlowVersion> {
    let mut draft = draft(flow, user).await?;

    if draft.graph != changes.graph || draft.stop_on_resolve != changes.stop_on_resolve {
        update!(draft {
            graph: changes.graph,
            stop_on_resolve: changes.stop_on_resolve,
        })
        .await?;
    }

    let max_alerts_per_run = changes.max_alerts_per_run.unwrap_or(flow.max_alerts_per_run);
    let max_runs_per_hour = changes.max_runs_per_hour.unwrap_or(flow.max_runs_per_hour);
    let is_changed = flow.name != changes.name
        || flow.description != changes.description
        || flow.max_alerts_per_run != max_alerts_per_run
        || flow.max_runs_per_hour != max_runs_per_hour;

    if is_changed {
        update!(flow {
            name: changes.name,
            description: changes.description,
            max_alerts_per_run,
            max_runs_per_hour,
            updated_by: user,
        })
        .await?;
    }

    Ok(draft)
}

pub async fn issues(graph: &Graph) -> laravel::Result<Vec<GraphIssue>> {
    Ok(validation::validate(graph, &References::load().await?))
}

/// Why a flow was not published.
pub enum Unpublishable {
    /// There is no draft, or it is what is published already.
    NothingToPublish,
    Issues(Vec<GraphIssue>),
}

/// Makes the draft the version new runs follow. A flow published for the first time starts enabled.
pub async fn publish(flow: &mut Flow, user: Option<Uuid>) -> laravel::Result<Result<FlowVersion, Unpublishable>> {
    let existing = flow
        .versions()
        .filter(FlowVersion::published_at.is_null())
        .first()
        .await?;

    let Some(mut draft) = existing else {
        return Ok(Err(Unpublishable::NothingToPublish));
    };

    if published(flow)
        .await?
        .is_some_and(|published| published.graph == draft.graph && published.stop_on_resolve == draft.stop_on_resolve)
    {
        return Ok(Err(Unpublishable::NothingToPublish));
    }

    let issues = issues(&draft.graph).await?;
    if !issues.is_empty() {
        return Ok(Err(Unpublishable::Issues(issues)));
    }

    let is_first = flow.published_version_id.is_none();
    // A rule's graph that was redrawn by hand no longer matches its form...
    let leaves_rule = flow.rule.as_ref().is_some_and(|rule| rule.graph() != draft.graph);

    db::transaction(async |_| {
        update!(draft {
            published_at: laravel::now(),
            published_by: user,
        })
        .await?;

        let mut changes = flow.update().published_version_id(draft.id).updated_by(user);

        if is_first {
            changes = changes.enabled(true);
        }

        if leaves_rule {
            changes = changes.origin(FlowOrigin::Custom).rule(None::<RuleForm>);
        }

        changes.await?;

        rebuild_triggers(flow).await
    })
    .await?;

    Ok(Ok(draft))
}

/// Turns a flow on or off. Turning it off stops the runs it has under way.
pub async fn enable(flow: &mut Flow, enabled: bool, user: Option<Uuid>) -> laravel::Result<()> {
    db::transaction(async |_| {
        update!(flow {
            enabled,
            updated_by: user
        })
        .await?;

        rebuild_triggers(flow).await
    })
    .await?;

    if !enabled {
        stop_runs(flow, "disabled").await?;
    }

    Ok(())
}

/// Takes a flow out of use and out of sight. Its runs stay as history.
pub async fn archive(flow: &mut Flow, user: Option<Uuid>) -> laravel::Result<()> {
    db::transaction(async |_| {
        update!(flow {
            enabled: false,
            archived_at: laravel::now(),
            updated_by: user,
        })
        .await?;

        rebuild_triggers(flow).await
    })
    .await?;

    stop_runs(flow, "archived").await
}

async fn stop_runs(flow: &Flow, reason: &str) -> laravel::Result<()> {
    stop(FlowRun::flow_id.eq(flow.id), reason).await
}

/// Stops the runs about a monitor that is being deleted. Nothing would end them before their
/// longest wait is over: the incident they wait on goes with the monitor.
pub async fn stop_runs_about(monitor_id: Uuid) -> laravel::Result<()> {
    stop(FlowRun::monitor_id.eq(monitor_id), "monitor_deleted").await
}

/// The same for several monitors at once.
pub async fn stop_runs_about_any(monitor_ids: &[Uuid]) -> laravel::Result<()> {
    stop(FlowRun::monitor_id.is_in(monitor_ids), "monitor_deleted").await
}

/// The same for a service.
pub async fn stop_runs_about_service(service_id: Uuid) -> laravel::Result<()> {
    stop(FlowRun::service_id.eq(service_id), "service_deleted").await
}

async fn stop(which: db::Condition, reason: &str) -> laravel::Result<()> {
    let runs = scope::runs()
        .filter(which)
        .filter(FlowRun::mode.eq(RunMode::Live) & FlowRun::status.is_in([RunStatus::Running, RunStatus::Waiting]))
        .pluck(FlowRun::id)
        .await?;

    for id in runs {
        let stopped = db::transaction(async |_| {
            let run = scope::runs()
                .filter(FlowRun::id.eq(id))
                .lock_for_update()
                .first()
                .await?;
            let Some(mut run) = run.filter(FlowRun::is_live) else {
                return Ok(None);
            };

            runtime::end(&mut run, RunStatus::Cancelled, Some(reason), None).await?;

            Ok(run.workflow_run_id)
        })
        .await?;

        if let Some(workflow_run_id) = stopped {
            workflow::cancel(workflow_run_id).reason(reason).await?;
        }
    }

    Ok(())
}

/// Copies an earlier version into the draft, to be looked over and published again.
pub async fn restore(flow: &Flow, version: &FlowVersion, user: Option<Uuid>) -> laravel::Result<FlowVersion> {
    let mut draft = draft(flow, user).await?;

    update!(draft {
        graph: version.graph.clone(),
        stop_on_resolve: version.stop_on_resolve,
    })
    .await?;

    Ok(draft)
}

/// Saves a quick rule as a flow that is live at once, unless the graph it stands for has problems.
pub async fn create_rule(rule: RuleForm, user: Option<Uuid>) -> laravel::Result<Result<Flow, Vec<GraphIssue>>> {
    let issues = issues(&rule.graph()).await?;
    if !issues.is_empty() {
        return Ok(Err(issues));
    }

    let flow = db::transaction(async |_| {
        let mut flow = create(NewFlow {
            name: rule.name.clone(),
            graph: rule.graph(),
            origin: FlowOrigin::Rule,
            template_key: None,
            created_by: user,
        })
        .await?;

        let mut draft = draft(&flow, user).await?;
        update!(draft {
            stop_on_resolve: rule.stops_on_resolve()
        })
        .await?;
        update!(flow { rule: Some(rule) }).await?;

        publish_checked(&mut flow, user).await?;

        Ok(flow)
    })
    .await?;

    Ok(Ok(flow))
}

pub async fn update_rule(
    flow: &mut Flow,
    rule: RuleForm,
    user: Option<Uuid>,
) -> laravel::Result<Result<(), Vec<GraphIssue>>> {
    let issues = issues(&rule.graph()).await?;
    if !issues.is_empty() {
        return Ok(Err(issues));
    }

    db::transaction(async |_| {
        let mut draft = draft(flow, user).await?;

        update!(draft {
            graph: rule.graph(),
            stop_on_resolve: rule.stops_on_resolve(),
        })
        .await?;
        update!(flow {
            name: rule.name.clone(),
            rule: Some(rule),
            updated_by: user,
        })
        .await?;

        publish_checked(flow, user).await
    })
    .await?;

    Ok(Ok(()))
}

/// Publishes a draft whose graph was checked just before; anything in the way now rolls the save back.
async fn publish_checked(flow: &mut Flow, user: Option<Uuid>) -> laravel::Result<()> {
    match publish(flow, user).await? {
        Ok(_) | Err(Unpublishable::NothingToPublish) => Ok(()),
        Err(Unpublishable::Issues(_)) => Err(laravel::Error::msg("the rule could not be published")),
    }
}

/// Rewrites which events start the flow. Called in the transaction of whatever changed that.
pub async fn rebuild_triggers(flow: &Flow) -> laravel::Result<()> {
    scope::triggers()
        .filter(FlowTrigger::flow_id.eq(flow.id))
        .delete()
        .await?;

    if !flow.enabled || flow.archived_at.is_some() {
        return Ok(());
    }

    let Some(version) = published(flow).await? else {
        return Ok(());
    };
    let Some((node, kind, scope)) = version.graph.trigger() else {
        return Ok(());
    };
    let Some(event) = kind.event() else {
        return Ok(());
    };

    let scope_ids: Vec<Option<Uuid>> = match scope.ids() {
        [] => vec![None],
        ids => ids.iter().copied().map(Some).collect(),
    };

    for scope_id in scope_ids {
        create!(FlowTrigger {
            team_id: flow.team_id,
            flow_id: flow.id,
            flow_version_id: version.id,
            node_id: node.id.clone(),
            event_type: event.name(),
            scope_kind: scope.kind(),
            scope_id,
        })
        .await?;
    }

    Ok(())
}
