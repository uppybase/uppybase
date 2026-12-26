use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::automations::events::EventType;
use crate::automations::graph::{
    Condition, Config, Delay, Node, Notify, NotifyAlerted, Remind, Trigger, WaitForResolve,
};
use crate::automations::messages::{self, VariableDefinition};

/// Every node a flow can hold. The names are stored in graphs, so they never change.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, laravel::prelude::Enum)]
pub enum NodeKind {
    #[serde(rename = "trigger.monitor_down")]
    MonitorDown,
    #[serde(rename = "trigger.monitor_up")]
    MonitorUp,
    #[serde(rename = "trigger.certificate_expiring")]
    CertificateExpiring,
    #[serde(rename = "trigger.certificate_renewed")]
    CertificateRenewed,
    #[serde(rename = "trigger.service_down")]
    ServiceDown,
    #[serde(rename = "trigger.service_up")]
    ServiceUp,
    #[serde(rename = "trigger.service_degraded")]
    ServiceDegraded,
    #[serde(rename = "trigger.service_at_risk")]
    ServiceAtRisk,
    #[serde(rename = "logic.condition")]
    Condition,
    #[serde(rename = "logic.delay")]
    Delay,
    #[serde(rename = "logic.wait_for_resolve")]
    WaitForResolve,
    #[serde(rename = "action.notify")]
    Notify,
    #[serde(rename = "action.notify_alerted")]
    NotifyAlerted,
    #[serde(rename = "action.remind")]
    Remind,
    #[serde(rename = "action.notify_subscribers")]
    NotifySubscribers,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeCategory {
    Trigger,
    Logic,
    Action,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Handle {
    pub id: &'static str,
    /// The main path; the editor draws the others quieter.
    pub primary: bool,
}

/// What the editor needs to know about a node type.
#[derive(Clone, Debug, Serialize)]
pub struct NodeDefinition {
    #[serde(rename = "type")]
    pub kind: NodeKind,
    pub category: NodeCategory,
    pub version: u16,
    pub handles: &'static [Handle],
    pub default_config: Value,
    pub variables: Vec<VariableDefinition>,
    pub allowed_after: &'static [NodeCategory],
}

pub fn definitions() -> Vec<NodeDefinition> {
    NodeKind::ALL.into_iter().map(NodeKind::definition).collect()
}

const fn primary(id: &'static str) -> Handle {
    Handle { id, primary: true }
}

const fn secondary(id: &'static str) -> Handle {
    Handle { id, primary: false }
}

const NEXT: &[Handle] = &[primary("next")];
const BRANCHES: &[Handle] = &[primary("true"), secondary("false")];
const WAIT_ENDS: &[Handle] = &[primary("timeout"), secondary("resolved")];
const NOTIFY_ENDS: &[Handle] = &[primary("next"), secondary("failed")];
const DONE: &[Handle] = &[primary("done")];

impl NodeKind {
    pub const ALL: [NodeKind; 15] = [
        NodeKind::MonitorDown,
        NodeKind::MonitorUp,
        NodeKind::CertificateExpiring,
        NodeKind::CertificateRenewed,
        NodeKind::ServiceDown,
        NodeKind::ServiceUp,
        NodeKind::ServiceDegraded,
        NodeKind::ServiceAtRisk,
        NodeKind::Condition,
        NodeKind::Delay,
        NodeKind::WaitForResolve,
        NodeKind::Notify,
        NodeKind::NotifyAlerted,
        NodeKind::Remind,
        NodeKind::NotifySubscribers,
    ];

    /// The trigger that starts flows on an event.
    pub fn of_event(event: EventType) -> NodeKind {
        match event {
            EventType::MonitorDown => NodeKind::MonitorDown,
            EventType::MonitorUp => NodeKind::MonitorUp,
            EventType::CertificateExpiring => NodeKind::CertificateExpiring,
            EventType::CertificateRenewed => NodeKind::CertificateRenewed,
            EventType::ServiceDown => NodeKind::ServiceDown,
            EventType::ServiceUp => NodeKind::ServiceUp,
            EventType::ServiceDegraded => NodeKind::ServiceDegraded,
            EventType::ServiceAtRisk => NodeKind::ServiceAtRisk,
        }
    }

    pub fn named(name: &str) -> Option<NodeKind> {
        Self::ALL.into_iter().find(|kind| kind.name() == name)
    }

    pub fn name(self) -> &'static str {
        match self {
            NodeKind::MonitorDown => "trigger.monitor_down",
            NodeKind::MonitorUp => "trigger.monitor_up",
            NodeKind::CertificateExpiring => "trigger.certificate_expiring",
            NodeKind::CertificateRenewed => "trigger.certificate_renewed",
            NodeKind::ServiceDown => "trigger.service_down",
            NodeKind::ServiceUp => "trigger.service_up",
            NodeKind::ServiceDegraded => "trigger.service_degraded",
            NodeKind::ServiceAtRisk => "trigger.service_at_risk",
            NodeKind::Condition => "logic.condition",
            NodeKind::Delay => "logic.delay",
            NodeKind::WaitForResolve => "logic.wait_for_resolve",
            NodeKind::Notify => "action.notify",
            NodeKind::NotifyAlerted => "action.notify_alerted",
            NodeKind::Remind => "action.remind",
            NodeKind::NotifySubscribers => "action.notify_subscribers",
        }
    }

    pub fn category(self) -> NodeCategory {
        match self {
            NodeKind::MonitorDown
            | NodeKind::MonitorUp
            | NodeKind::CertificateExpiring
            | NodeKind::CertificateRenewed
            | NodeKind::ServiceDown
            | NodeKind::ServiceUp
            | NodeKind::ServiceDegraded
            | NodeKind::ServiceAtRisk => NodeCategory::Trigger,
            NodeKind::Condition | NodeKind::Delay | NodeKind::WaitForResolve => NodeCategory::Logic,
            NodeKind::Notify | NodeKind::NotifyAlerted | NodeKind::Remind | NodeKind::NotifySubscribers => {
                NodeCategory::Action
            }
        }
    }

    pub fn is_trigger(self) -> bool {
        self.category() == NodeCategory::Trigger
    }

    /// Whether it tells the team something. Visitors who subscribed to a status page are not the team.
    pub fn alerts_team(self) -> bool {
        self.category() == NodeCategory::Action && self != NodeKind::NotifySubscribers
    }

    /// The event a trigger starts on.
    pub fn event(self) -> Option<EventType> {
        match self {
            NodeKind::MonitorDown => Some(EventType::MonitorDown),
            NodeKind::MonitorUp => Some(EventType::MonitorUp),
            NodeKind::CertificateExpiring => Some(EventType::CertificateExpiring),
            NodeKind::CertificateRenewed => Some(EventType::CertificateRenewed),
            NodeKind::ServiceDown => Some(EventType::ServiceDown),
            NodeKind::ServiceUp => Some(EventType::ServiceUp),
            NodeKind::ServiceDegraded => Some(EventType::ServiceDegraded),
            NodeKind::ServiceAtRisk => Some(EventType::ServiceAtRisk),
            _ => None,
        }
    }

    /// The config version new nodes are written in. Raising it needs a step in `upgrade`.
    pub fn version(self) -> u16 {
        1
    }

    pub fn handles(self) -> &'static [Handle] {
        match self {
            NodeKind::MonitorDown
            | NodeKind::MonitorUp
            | NodeKind::CertificateExpiring
            | NodeKind::CertificateRenewed
            | NodeKind::ServiceDown
            | NodeKind::ServiceUp
            | NodeKind::ServiceDegraded
            | NodeKind::ServiceAtRisk
            | NodeKind::Delay
            | NodeKind::NotifyAlerted
            | NodeKind::NotifySubscribers => NEXT,
            NodeKind::Condition => BRANCHES,
            NodeKind::WaitForResolve => WAIT_ENDS,
            NodeKind::Notify => NOTIFY_ENDS,
            NodeKind::Remind => DONE,
        }
    }

    pub fn has_handle(self, id: &str) -> bool {
        self.handles().iter().any(|handle| handle.id == id)
    }

    /// The event types whose flows may hold this node; `None` allows it anywhere.
    /// Waiting and reminding follow an open incident or what else is wrong with a service, which not every event is the start of.
    pub fn needs_trigger(self) -> Option<&'static [NodeKind]> {
        match self {
            NodeKind::WaitForResolve | NodeKind::Remind => Some(&[
                NodeKind::MonitorDown,
                NodeKind::ServiceDown,
                NodeKind::ServiceDegraded,
                NodeKind::ServiceAtRisk,
            ]),
            NodeKind::NotifyAlerted => Some(&[
                NodeKind::MonitorDown,
                NodeKind::MonitorUp,
                NodeKind::ServiceDown,
                NodeKind::ServiceUp,
                NodeKind::ServiceDegraded,
                NodeKind::ServiceAtRisk,
            ]),
            // Pages tell subscribers of outages. The recovery follows by itself.
            NodeKind::NotifySubscribers => Some(&[NodeKind::MonitorDown, NodeKind::ServiceDown]),
            _ => None,
        }
    }

    pub fn allowed_after(self) -> &'static [NodeCategory] {
        if self.is_trigger() {
            &[]
        } else {
            &[NodeCategory::Trigger, NodeCategory::Logic, NodeCategory::Action]
        }
    }

    pub fn default_config(self) -> Value {
        match self {
            NodeKind::MonitorDown
            | NodeKind::MonitorUp
            | NodeKind::CertificateExpiring
            | NodeKind::CertificateRenewed
            | NodeKind::ServiceDown
            | NodeKind::ServiceUp
            | NodeKind::ServiceDegraded
            | NodeKind::ServiceAtRisk => json!({ "scope": { "kind": "all" } }),
            NodeKind::Condition => json!({ "match": "all", "rules": [] }),
            NodeKind::Delay => json!({ "seconds": 300 }),
            NodeKind::WaitForResolve => json!({ "timeout_seconds": 900 }),
            NodeKind::Notify => json!({ "targets": { "kind": "monitor_channels" }, "message": null }),
            NodeKind::NotifyAlerted => json!({ "message": null }),
            NodeKind::NotifySubscribers => json!({}),
            NodeKind::Remind => json!({
                "targets": { "kind": "monitor_channels" },
                "interval_seconds": 1800,
                "max_times": null,
                "message": null,
            }),
        }
    }

    pub fn definition(self) -> NodeDefinition {
        NodeDefinition {
            kind: self,
            category: self.category(),
            version: self.version(),
            handles: self.handles(),
            default_config: self.default_config(),
            variables: self.event().map(messages::variables).unwrap_or_default(),
            allowed_after: self.allowed_after(),
        }
    }

    /// Reads a stored node's config, whatever version it was written in.
    pub fn parse(self, node: &Node) -> Result<Config, String> {
        let config = self.upgrade(node.version, node.config.clone())?;

        fn read<T: serde::de::DeserializeOwned>(config: Value) -> Result<T, String> {
            serde_json::from_value(config).map_err(|error| error.to_string())
        }

        Ok(match self {
            NodeKind::MonitorDown
            | NodeKind::MonitorUp
            | NodeKind::CertificateExpiring
            | NodeKind::CertificateRenewed
            | NodeKind::ServiceDown
            | NodeKind::ServiceUp
            | NodeKind::ServiceDegraded
            | NodeKind::ServiceAtRisk => Config::Trigger {
                scope: read::<Trigger>(config)?.scope,
            },
            NodeKind::Condition => Config::Condition(read::<Condition>(config)?),
            NodeKind::Delay => Config::Delay(read::<Delay>(config)?),
            NodeKind::WaitForResolve => Config::WaitForResolve(read::<WaitForResolve>(config)?),
            NodeKind::Notify => Config::Notify(read::<Notify>(config)?),
            NodeKind::NotifyAlerted => Config::NotifyAlerted(read::<NotifyAlerted>(config)?),
            NodeKind::Remind => Config::Remind(read::<Remind>(config)?),
            NodeKind::NotifySubscribers => Config::NotifySubscribers,
        })
    }

    /// Brings a config written in an older version up to the current one, one version at a time, so
    /// published graphs keep running after a node type changes shape.
    fn upgrade(self, from: u16, mut config: Value) -> Result<Value, String> {
        if from == 0 || from > self.version() {
            return Err(format!("version {from} of {} is not known", self.name()));
        }

        for version in from..self.version() {
            config = self.upgrade_from(version, config);
        }

        Ok(config)
    }

    // Each change of shape adds an arm here, such as `(NodeKind::Delay, 1) => minutes_to_seconds(config)`...
    fn upgrade_from(self, _version: u16, config: Value) -> Value {
        config
    }
}
