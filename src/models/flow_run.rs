use laravel::model::{BelongsTo, HasMany, model};
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use laravel::workflow::RunId;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::models::{Flow, FlowVersion};

/// One event going through one flow version.
#[model]
pub struct FlowRun {
    pub id: Uuid,
    pub team_id: Option<Uuid>,
    pub flow_id: Uuid,
    pub flow_version_id: Uuid,
    pub event_id: Uuid,
    pub monitor_id: Option<Uuid>,
    pub service_id: Option<Uuid>,
    pub incident_id: Option<Uuid>,
    /// `flow:incident`, or `flow:event` without an incident or for a service, so an event starts a flow once.
    pub dedupe_key: String,
    #[default]
    pub mode: RunMode,
    #[default]
    pub status: RunStatus,
    /// Why a run ended other than by finishing, such as `resolved`.
    pub reason: Option<String>,
    /// The node a waiting run sits in.
    pub waiting_for: Option<String>,
    pub workflow_run_id: Option<RunId>,
    pub started_at: Timestamp,
    pub finished_at: Option<Timestamp>,
    pub error: Option<String>,

    #[belongs_to]
    pub flow: BelongsTo<Flow>,
    #[belongs_to]
    pub flow_version: BelongsTo<FlowVersion>,
    #[has_many]
    pub steps: HasMany<FlowRunStep>,
}

impl FlowRun {
    pub fn is_live(&self) -> bool {
        matches!(self.status, RunStatus::Running | RunStatus::Waiting)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum RunMode {
    #[default]
    Live,
    /// Tried from the editor: nothing is sent and nothing waits.
    Test,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    #[default]
    Running,
    Waiting,
    Completed,
    Failed,
    Cancelled,
}

/// What one step of a run did, for the trace.
#[model]
pub struct FlowRunStep {
    pub id: Uuid,
    pub flow_run_id: Uuid,
    pub node_id: String,
    /// The durable step's name. A node that repeats, such as a reminder, has a row per step.
    #[serde(skip)]
    pub step: String,
    pub status: StepStatus,
    /// The handle the step left by.
    pub handle: Option<String>,
    pub output: Option<Value>,
    pub error: Option<String>,
    pub started_at: Timestamp,
    pub finished_at: Option<Timestamp>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum StepStatus {
    Succeeded,
    Skipped,
    Failed,
    Waiting,
}
