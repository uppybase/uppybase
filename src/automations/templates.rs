use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::automations::catalog::NodeKind;
use crate::automations::graph::{Edge, Graph, Node, Position};

/// The starting points offered for a new automation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, laravel::prelude::Enum)]
#[serde(rename_all = "snake_case")]
pub enum TemplateKey {
    Blank,
    DownAndUp,
    RemindUntilResolved,
    EscalateAfter,
    CertificateExpiring,
    ServiceDownAndUp,
}

impl TemplateKey {
    pub const ALL: [TemplateKey; 6] = [
        TemplateKey::Blank,
        TemplateKey::DownAndUp,
        TemplateKey::RemindUntilResolved,
        TemplateKey::EscalateAfter,
        TemplateKey::CertificateExpiring,
        TemplateKey::ServiceDownAndUp,
    ];

    pub fn name(self) -> &'static str {
        match self {
            TemplateKey::Blank => "blank",
            TemplateKey::DownAndUp => "down_and_up",
            TemplateKey::RemindUntilResolved => "remind_until_resolved",
            TemplateKey::EscalateAfter => "escalate_after",
            TemplateKey::CertificateExpiring => "certificate_expiring",
            TemplateKey::ServiceDownAndUp => "service_down_and_up",
        }
    }

    pub fn graph(self) -> Graph {
        let monitor_channels = json!({ "targets": { "kind": "monitor_channels" }, "message": null });
        let mut chain = Chain::default();

        match self {
            TemplateKey::Blank => {}
            TemplateKey::DownAndUp | TemplateKey::ServiceDownAndUp => {
                let trigger = match self {
                    TemplateKey::ServiceDownAndUp => NodeKind::ServiceDown,
                    _ => NodeKind::MonitorDown,
                };
                chain.add("trigger", trigger, None);
                chain.add("notify", NodeKind::Notify, Some(monitor_channels));
                chain.add(
                    "wait",
                    NodeKind::WaitForResolve,
                    Some(json!({ "timeout_seconds": LONGEST_WAIT })),
                );
                chain.branch("resolved");
                chain.add("recovered", NodeKind::NotifyAlerted, None);
            }
            TemplateKey::RemindUntilResolved => {
                chain.add("trigger", NodeKind::MonitorDown, None);
                chain.add("notify", NodeKind::Notify, Some(monitor_channels));
                chain.add("remind", NodeKind::Remind, None);
            }
            TemplateKey::EscalateAfter => {
                chain.add("trigger", NodeKind::MonitorDown, None);
                chain.add("notify", NodeKind::Notify, Some(monitor_channels));
                chain.add("wait", NodeKind::WaitForResolve, None);
                chain.branch("timeout");
                chain.add(
                    "escalate",
                    NodeKind::Notify,
                    Some(json!({ "targets": { "kind": "channels", "channel_ids": [] }, "message": null })),
                );
            }
            TemplateKey::CertificateExpiring => {
                chain.add("trigger", NodeKind::CertificateExpiring, None);
                chain.add("notify", NodeKind::Notify, Some(monitor_channels));
            }
        }

        chain.into_graph()
    }
}

/// As long as a flow waits for a recovery it wants to announce: 90 days.
pub const LONGEST_WAIT: u32 = 90 * 24 * 60 * 60;

/// Builds a graph left to right, the way the editor draws it: each node hangs off the one before it,
/// by that node's main handle unless `branch` names another.
const COLUMN: f64 = 320.0;
const ROW: f64 = 160.0;

#[derive(Default)]
pub struct Chain {
    nodes: Vec<Node>,
    edges: Vec<Edge>,
    handle: Option<&'static str>,
    tail: Option<String>,
}

impl Chain {
    pub fn add(&mut self, id: &str, kind: NodeKind, config: Option<Value>) -> &mut Self {
        let from = self.tail.replace(id.to_owned());
        let handle = from
            .as_deref()
            .map(|tail| self.handle.take().unwrap_or_else(|| main_handle(&self.nodes, tail)));
        let position = from.as_deref().map_or_else(Position::default, |tail| self.after(tail));

        self.nodes.push(Node {
            id: id.to_owned(),
            kind: kind.name().to_owned(),
            version: kind.version(),
            config: config.unwrap_or_else(|| kind.default_config()),
            position,
        });

        if let (Some(tail), Some(handle)) = (from, handle) {
            self.connect(&tail, handle, id);
        }

        self
    }

    /// One column right of `source`, and one row lower for every branch that already leaves it.
    fn after(&self, source: &str) -> Position {
        let at = self
            .nodes
            .iter()
            .find(|node| node.id == source)
            .map(|node| node.position)
            .unwrap_or_default();
        let branches = self.edges.iter().filter(|edge| edge.source == source).count();

        Position {
            x: at.x + COLUMN,
            y: at.y + branches as f64 * ROW,
        }
    }

    /// The next node hangs off this handle of the last one.
    pub fn branch(&mut self, handle: &'static str) -> &mut Self {
        self.handle = Some(handle);
        self
    }

    /// Continues from an earlier node, to hang a second branch off it.
    pub fn back_to(&mut self, id: &str, handle: &'static str) -> &mut Self {
        self.tail = Some(id.to_owned());
        self.handle = Some(handle);
        self
    }

    pub fn connect(&mut self, source: &str, handle: &str, target: &str) -> &mut Self {
        self.edges.push(Edge {
            id: format!("{source}.{handle}-{target}"),
            source: source.to_owned(),
            source_handle: handle.to_owned(),
            target: target.to_owned(),
        });
        self
    }

    pub fn into_graph(self) -> Graph {
        Graph::new(self.nodes, self.edges)
    }
}

fn main_handle(nodes: &[Node], id: &str) -> &'static str {
    nodes
        .iter()
        .find(|node| node.id == id)
        .and_then(Node::kind)
        .and_then(|kind| kind.handles().first())
        .map_or("next", |handle| handle.id)
}
