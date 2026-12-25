use std::collections::HashMap;

use laravel::db;
use laravel::str::Uuid;
use laravel::validation::Validate;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::automations::catalog::NodeKind;

pub const GRAPH_SCHEMA: i16 = 1;

/// What a flow version stores. Node configs stay untyped here, so a draft with a half-filled node still saves.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, Validate, db::Json)]
pub struct Graph {
    pub schema: i16,
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Validate)]
pub struct Node {
    /// Stable within a flow; the durable run names its steps after it.
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub version: u16,
    pub config: Value,
    pub position: Position,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, Validate)]
pub struct Position {
    pub x: f64,
    pub y: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Validate)]
pub struct Edge {
    pub id: String,
    pub source: String,
    pub source_handle: String,
    pub target: String,
}

impl Graph {
    pub fn new(nodes: Vec<Node>, edges: Vec<Edge>) -> Self {
        Self {
            schema: GRAPH_SCHEMA,
            nodes,
            edges,
        }
    }

    pub fn node(&self, id: &str) -> Option<&Node> {
        self.nodes.iter().find(|node| node.id == id)
    }

    pub fn triggers(&self) -> impl Iterator<Item = &Node> {
        self.nodes
            .iter()
            .filter(|node| node.kind().is_some_and(NodeKind::is_trigger))
    }

    /// The trigger of a graph that has exactly one, with its event type and scope.
    pub fn trigger(&self) -> Option<(&Node, NodeKind, Scope)> {
        let mut triggers = self.triggers();
        let node = triggers.next().filter(|_| triggers.next().is_none())?;
        let kind = node.kind()?;

        match kind.parse(node).ok()? {
            Config::Trigger { scope } => Some((node, kind, scope)),
            _ => None,
        }
    }

    /// The nodes a handle leads to, top to bottom and then left to right, which is the order they run in.
    pub fn targets(&self, source: &str, handle: &str) -> Vec<&Node> {
        let mut targets: Vec<&Node> = self
            .edges
            .iter()
            .filter(|edge| edge.source == source && edge.source_handle == handle)
            .filter_map(|edge| self.node(&edge.target))
            .collect();

        targets.sort_by(|a, b| {
            (a.position.y, a.position.x)
                .partial_cmp(&(b.position.y, b.position.x))
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.id.cmp(&b.id))
        });
        targets.dedup_by(|a, b| a.id == b.id);

        targets
    }

    pub fn is_connected(&self, source: &str, handle: &str) -> bool {
        self.edges
            .iter()
            .any(|edge| edge.source == source && edge.source_handle == handle && self.node(&edge.target).is_some())
    }

    /// Whether the team hears something from this flow.
    pub fn alerts_team(&self) -> bool {
        self.nodes
            .iter()
            .any(|node| node.kind().is_some_and(NodeKind::alerts_team))
    }

    /// Every node's outgoing edges, for walking the graph.
    pub fn outgoing(&self) -> HashMap<&str, Vec<&Edge>> {
        let mut outgoing: HashMap<&str, Vec<&Edge>> = HashMap::new();

        for edge in &self.edges {
            outgoing.entry(edge.source.as_str()).or_default().push(edge);
        }

        outgoing
    }
}

impl Node {
    pub fn kind(&self) -> Option<NodeKind> {
        NodeKind::named(&self.kind)
    }
}

/// A node's config, read through its type's upgrade path into the current shape.
#[derive(Clone, Debug, PartialEq)]
pub enum Config {
    Trigger {
        scope: Scope,
    },
    Condition(Condition),
    Delay(Delay),
    WaitForResolve(WaitForResolve),
    Notify(Notify),
    NotifyAlerted(NotifyAlerted),
    Remind(Remind),
    /// The page decides what is said and to whom, so there is nothing to choose.
    NotifySubscribers,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Trigger {
    pub scope: Scope,
}

/// Which monitors or services a trigger listens to. Several ids match any of them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Scope {
    All,
    Monitor {
        ids: Vec<Uuid>,
    },
    Group {
        ids: Vec<Uuid>,
    },
    Tag {
        ids: Vec<Uuid>,
    },
    Environment {
        ids: Vec<Uuid>,
    },
    /// For a trigger about monitors, the monitors that play a role in these services.
    Service {
        ids: Vec<Uuid>,
    },
}

impl Scope {
    pub fn kind(&self) -> &'static str {
        match self {
            Scope::All => "all",
            Scope::Monitor { .. } => "monitor",
            Scope::Group { .. } => "group",
            Scope::Tag { .. } => "tag",
            Scope::Environment { .. } => "environment",
            Scope::Service { .. } => "service",
        }
    }

    /// Whether a trigger about services can listen to it. Services have no tags or environment of their own.
    pub fn fits_services(&self) -> bool {
        matches!(self, Scope::All | Scope::Group { .. } | Scope::Service { .. })
    }

    pub fn ids(&self) -> &[Uuid] {
        match self {
            Scope::All => &[],
            Scope::Monitor { ids }
            | Scope::Group { ids }
            | Scope::Tag { ids }
            | Scope::Environment { ids }
            | Scope::Service { ids } => ids,
        }
    }
}

/// Where a notify or remind node sends: chosen channels, or the channels set on the monitor itself. For a
/// service those are the channels of the monitors in it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Targets {
    Channels { channel_ids: Vec<Uuid> },
    MonitorChannels,
}

/// Replaces the standard text. Either part may use the trigger's `{{ monitor.name }}`-style variables.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MessageOverride {
    pub title: Option<String>,
    pub body: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Condition {
    #[serde(rename = "match")]
    pub matching: Matching,
    pub rules: Vec<ConditionRule>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Matching {
    All,
    Any,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ConditionRule {
    pub field: ConditionField,
    pub operator: ConditionOperator,
    pub value: ConditionValue,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConditionField {
    Monitor,
    Group,
    Tag,
    Environment,
    MonitorKind,
    Service,
    DownForSeconds,
}

impl ConditionField {
    /// Whether it can be asked of a service.
    pub fn fits_services(self) -> bool {
        matches!(
            self,
            ConditionField::Service | ConditionField::Group | ConditionField::DownForSeconds
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConditionOperator {
    In,
    NotIn,
    Gte,
    Lte,
}

/// Ids or monitor kinds for `in` and `not_in`; a number of seconds for `gte` and `lte`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ConditionValue {
    List(Vec<String>),
    Number(i64),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Delay {
    pub seconds: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WaitForResolve {
    pub timeout_seconds: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Notify {
    pub targets: Targets,
    pub message: Option<MessageOverride>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NotifyAlerted {
    pub message: Option<MessageOverride>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Remind {
    pub targets: Targets,
    /// `None` follows each monitor's own reminder setting, and a monitor without one is not reminded about. A
    /// service follows the shortest among its monitors.
    pub interval_seconds: Option<u32>,
    /// `None` keeps reminding until the incident resolves.
    pub max_times: Option<u32>,
    pub message: Option<MessageOverride>,
}
