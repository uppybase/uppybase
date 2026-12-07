use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::validation::{Sometimes, invalid};
use serde_json::{Value, json};

use crate::actions::logs::{self, Event};
use crate::automations::flows::{self, DraftChanges, NewFlow};
use crate::automations::graph::Graph;
use crate::automations::options::EditorOptions;
use crate::automations::templates::TemplateKey;
use crate::automations::{catalog, matching, validation, views};
use crate::http::toast;
use crate::models::{Flow, FlowOrigin, FlowRun, User};

/// More than a canvas can sensibly hold; beyond it a draft is refused rather than stored.
const MOST_NODES: usize = 500;
const MOST_EDGES: usize = 2000;
const RECENT_RUNS: u64 = 10;

/// The session key the trace of a test run travels under, from the test to the editor it returns to.
pub const TEST_RUN: &str = "automation_test_run";

#[laravel::input]
#[validate(authenticated)]
pub struct NewAutomation {
    #[validate(required, max_length(255))]
    name: String,
    template: TemplateKey,
}

#[laravel::input]
#[validate(authenticated)]
pub struct AutomationDraft {
    #[validate(required, max_length(255))]
    name: String,
    #[validate(max_length(2000))]
    description: Option<String>,
    stop_on_resolve: bool,
    graph: Graph,
    /// Left out, the automation keeps its limit; sent as null, it has none.
    #[validate(between(1, 10000), label = "alerts per run")]
    max_alerts_per_run: Sometimes<Option<i32>>,
    #[validate(between(1, 10000), label = "runs per hour")]
    max_runs_per_hour: Sometimes<Option<i32>>,
}

pub async fn index() -> laravel::Result<Page> {
    let automations = views::automations().await?;
    let silent_monitors: Vec<Value> = matching::silent_monitors()
        .await?
        .iter()
        .map(|monitor| json!({ "id": monitor.id, "name": monitor.name }))
        .collect();

    Ok(inertia::render(
        "automations/Index",
        props! { automations, silent_monitors },
    ))
}

pub async fn create() -> laravel::Result<Page> {
    let templates: Vec<Value> = TemplateKey::ALL
        .into_iter()
        .map(|key| json!({ "key": key, "graph": key.graph() }))
        .collect();

    Ok(inertia::render(
        "automations/Create",
        props! { templates, catalog => catalog::definitions() },
    ))
}

pub async fn store(
    Authenticated(user): Authenticated<User>,
    Valid(form): Valid<NewAutomation>,
) -> laravel::Result<Redirect> {
    let is_blank = form.template == TemplateKey::Blank;
    let flow = flows::create(NewFlow {
        name: form.name.trim().to_owned(),
        graph: form.template.graph(),
        origin: if is_blank {
            FlowOrigin::Custom
        } else {
            FlowOrigin::Template
        },
        template_key: (!is_blank).then(|| form.template.name().to_owned()),
        created_by: Some(user.id),
    })
    .await?;

    logs::record(Event::AutomationCreated).on(&flow).await?;
    toast::success("automation_created", &flow.name)?;

    Ok(redirect!(edit, flow.id))
}

pub async fn edit(Authenticated(user): Authenticated<User>, flow: Flow, session: Session) -> laravel::Result<Page> {
    ensure_in_use(&flow)?;

    let draft = flows::draft(&flow, Some(user.id)).await?;
    let issues = flows::issues(&draft.graph).await?;
    let published = match flows::published(&flow).await? {
        Some(version) => Some(views::version(version).await?),
        None => None,
    };
    let test_run = match session.get::<Uuid>(TEST_RUN) {
        Some(id) => {
            FlowRun::query()
                .filter(FlowRun::id.eq(id) & FlowRun::flow_id.eq(flow.id))
                .first()
                .await?
        }
        None => None,
    };
    let test_run = match test_run {
        Some(run) => Some(views::trace(&run).await?),
        None => None,
    };

    // The editor saves as you draw and asks back only for what a save changes, so the rest waits to be asked for...
    let (versions_of, runs_of) = (flow.clone(), flow.clone());

    Ok(inertia::render(
        "automations/Edit",
        props! {
            automation => views::automation(&flow),
            draft => views::version(draft).await?,
            published,
            versions => inertia::lazy(async move || views::versions(&versions_of).await),
            catalog => inertia::lazy(async || Ok::<_, laravel::Error>(catalog::definitions())),
            options => inertia::lazy(async || EditorOptions::load().await),
            issues,
            test_run,
            recent_runs => inertia::lazy(async move || views::recent_runs(&runs_of, RECENT_RUNS).await),
        },
    ))
}

/// Stores the draft as it stands. Problems in the graph are for publishing to refuse, not for saving.
pub async fn update(
    Authenticated(user): Authenticated<User>,
    mut flow: Flow,
    Valid(form): Valid<AutomationDraft>,
) -> laravel::Result<Redirect> {
    ensure_in_use(&flow)?;

    if form.graph.nodes.len() > MOST_NODES || form.graph.edges.len() > MOST_EDGES {
        invalid!(graph => format!("An automation holds at most {} steps.", validation::MAX_NODES));
    }

    flows::save_draft(
        &mut flow,
        DraftChanges {
            name: form.name.trim().to_owned(),
            description: form.description,
            stop_on_resolve: form.stop_on_resolve,
            graph: form.graph,
            max_alerts_per_run: form.max_alerts_per_run.present().copied(),
            max_runs_per_hour: form.max_runs_per_hour.present().copied(),
        },
        Some(user.id),
    )
    .await?;

    Ok(Redirect::back())
}

/// Archives the automation: it stops, leaves the list, and keeps its history.
pub async fn destroy(Authenticated(user): Authenticated<User>, mut flow: Flow) -> laravel::Result<Redirect> {
    ensure_in_use(&flow)?;

    flows::archive(&mut flow, Some(user.id)).await?;

    logs::record(Event::AutomationArchived).on(&flow).await?;
    toast::success("automation_archived", &flow.name)?;

    Ok(redirect!(index))
}

/// An archived automation is gone as far as the pages can tell.
pub fn ensure_in_use(flow: &Flow) -> laravel::Result<()> {
    if flow.archived_at.is_some() {
        return Err(laravel::abort(404));
    }

    Ok(())
}
