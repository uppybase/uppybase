use laravel::model::{BelongsTo, Faker, HasMany, IntoCreate, create, factory, model};
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

use crate::automations::graph::Graph;
use crate::automations::rules::RuleForm;
use crate::models::FlowRun;

/// An automation: what happens after an event, drawn as a graph. Runs follow its published version.
#[model]
pub struct Flow {
    pub id: Uuid,
    pub team_id: Option<Uuid>,
    pub name: String,
    pub description: Option<String>,
    #[default]
    pub enabled: bool,
    #[default]
    pub origin: FlowOrigin,
    pub template_key: Option<String>,
    /// The form a quick rule was saved from, so it can be edited as a form again.
    pub rule: Option<RuleForm>,
    pub published_version_id: Option<Uuid>,
    /// Alerts one run may send before further ones are held; `None` is no limit.
    #[default]
    pub max_alerts_per_run: Option<i32>,
    /// Runs the flow may start per hour; `None` is no limit.
    #[default]
    pub max_runs_per_hour: Option<i32>,
    pub created_by: Option<Uuid>,
    pub updated_by: Option<Uuid>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    pub archived_at: Option<Timestamp>,

    #[has_many]
    pub versions: HasMany<FlowVersion>,
    #[has_many]
    pub runs: HasMany<FlowRun>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum FlowOrigin {
    #[default]
    Custom,
    Rule,
    /// Created with the installation to carry on the alerting monitors had before automations.
    Default,
    Template,
}

/// One state of a flow's graph. The row without `published_at` is the flow's single draft; published rows never change.
#[model]
pub struct FlowVersion {
    pub id: Uuid,
    pub flow_id: Uuid,
    pub number: i32,
    pub graph: Graph,
    #[default]
    pub graph_schema: i16,
    /// Stops runs when their incident resolves, unless they wait in a node whose `resolved` handle
    /// leads on. Versioned with the graph, so a run keeps what it started with.
    #[default]
    pub stop_on_resolve: bool,
    pub published_at: Option<Timestamp>,
    pub published_by: Option<Uuid>,
    pub created_by: Option<Uuid>,
    pub created_at: Timestamp,

    #[belongs_to]
    pub flow: BelongsTo<Flow>,
}

/// Which events start a flow, derived from its published version so matching an event is one indexed query.
#[model]
pub struct FlowTrigger {
    pub id: Uuid,
    pub team_id: Option<Uuid>,
    pub flow_id: Uuid,
    pub flow_version_id: Uuid,
    pub node_id: String,
    pub event_type: String,
    /// `all`, `monitor`, `group`, `tag` or `environment`.
    pub scope_kind: String,
    pub scope_id: Option<Uuid>,
}

#[factory(Flow)]
pub struct FlowFactory;

impl FlowFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<Flow> {
        create!(Flow { name: fake.name() })
    }
}
