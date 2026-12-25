use std::collections::{BTreeMap, HashMap, HashSet};

use laravel::str::Uuid;
use serde::Serialize;
use serde_json::{Value, json};

use crate::automations::catalog::{NodeCategory, NodeKind};
use crate::automations::events::EventType;
use crate::automations::graph::{
    Condition, ConditionField, ConditionOperator, ConditionValue, Config, Graph, MessageOverride, Node, Scope, Targets,
};
use crate::automations::messages;
use crate::automations::options::References;
use crate::automations::templates::LONGEST_WAIT;
use crate::models::ProbeKind;

pub const MAX_NODES: usize = 50;
/// How many nodes may follow one another, counted from the trigger.
pub const MAX_DEPTH: usize = 12;
/// How many graph steps one run may take before it is stopped. Reminder rounds have their own bound.
pub const MAX_STEPS: usize = 200;
/// The rounds one remind node sends at most. Each round is a stored step that every later advance
/// replays, so a reminder that never ends needs a bound; at a five-minute interval this is about a week.
pub const MAX_REMINDER_ROUNDS: u32 = 2_000;

const LONGEST_DELAY: u32 = 30 * 24 * 60 * 60;
const SHORTEST_REMINDER: u32 = 60;

/// Something that keeps a graph from being published. The pages word it from `code` and `params`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct GraphIssue {
    pub node_id: Option<String>,
    pub edge_id: Option<String>,
    pub code: &'static str,
    pub params: BTreeMap<&'static str, Value>,
}

impl GraphIssue {
    fn graph(code: &'static str) -> Self {
        Self {
            node_id: None,
            edge_id: None,
            code,
            params: BTreeMap::new(),
        }
    }

    fn node(node: &Node, code: &'static str) -> Self {
        Self {
            node_id: Some(node.id.clone()),
            ..Self::graph(code)
        }
    }

    fn edge(id: &str, code: &'static str) -> Self {
        Self {
            edge_id: Some(id.to_owned()),
            ..Self::graph(code)
        }
    }

    fn with(mut self, name: &'static str, value: impl Into<Value>) -> Self {
        self.params.insert(name, value.into());
        self
    }
}

/// Everything wrong with a graph. An empty list means it can be published and run.
pub fn validate(graph: &Graph, references: &References) -> Vec<GraphIssue> {
    let mut issues = Vec::new();

    if graph.nodes.len() > MAX_NODES {
        issues.push(GraphIssue::graph("too_many_nodes").with("max", MAX_NODES));
    }

    let mut seen = HashSet::new();
    for node in &graph.nodes {
        if !seen.insert(node.id.as_str()) {
            issues.push(GraphIssue::node(node, "duplicate_node"));
        }

        // A run names its steps after the node, with `:` and `#` setting apart what it adds...
        if node.id.is_empty() || node.id.contains([':', '#']) {
            issues.push(GraphIssue::node(node, "invalid_node_id"));
        }
    }

    let configs = configs(graph, &mut issues);
    let trigger = trigger(graph, &mut issues);

    edges(graph, &mut issues);

    let has_cycle = cycles(graph, &mut issues);

    if let Some(trigger) = trigger {
        reachability(graph, trigger, has_cycle, &mut issues);
    }

    let trigger_kind = trigger.and_then(Node::kind);
    for node in &graph.nodes {
        if let (Some(kind), Some(config)) = (node.kind(), configs.get(node.id.as_str())) {
            content(node, kind, config, trigger_kind, references, &mut issues);
        }
    }

    issues
}

fn configs<'a>(graph: &'a Graph, issues: &mut Vec<GraphIssue>) -> HashMap<&'a str, Config> {
    let mut configs = HashMap::new();

    for node in &graph.nodes {
        let Some(kind) = node.kind() else {
            issues.push(GraphIssue::node(node, "unknown_node").with("type", node.kind.clone()));
            continue;
        };

        match kind.parse(node) {
            Ok(config) => {
                configs.insert(node.id.as_str(), config);
            }
            Err(detail) => issues.push(GraphIssue::node(node, "invalid_config").with("detail", detail)),
        }
    }

    configs
}

fn trigger<'a>(graph: &'a Graph, issues: &mut Vec<GraphIssue>) -> Option<&'a Node> {
    let mut triggers = graph.triggers();
    let first = triggers.next();

    if first.is_none() {
        issues.push(GraphIssue::graph("no_trigger"));
    }

    for extra in triggers {
        issues.push(GraphIssue::node(extra, "several_triggers"));
    }

    first
}

fn edges(graph: &Graph, issues: &mut Vec<GraphIssue>) {
    for edge in &graph.edges {
        let (Some(source), Some(target)) = (graph.node(&edge.source), graph.node(&edge.target)) else {
            issues.push(GraphIssue::edge(&edge.id, "invalid_edge").with("detail", "dangling"));
            continue;
        };

        if source.kind().is_some_and(|kind| !kind.has_handle(&edge.source_handle)) {
            issues.push(
                GraphIssue::edge(&edge.id, "invalid_edge")
                    .with("detail", "handle")
                    .with("handle", edge.source_handle.clone()),
            );
        }

        let Some(kind) = target.kind() else {
            continue;
        };

        if kind.is_trigger() {
            issues.push(GraphIssue::edge(&edge.id, "invalid_edge").with("detail", "into_trigger"));
        } else if source
            .kind()
            .is_some_and(|source| !kind.allowed_after().contains(&source.category()))
        {
            issues.push(GraphIssue::edge(&edge.id, "invalid_edge").with("detail", "not_allowed_after"));
        }
    }
}

/// Reports every node that can reach itself, and whether any can.
fn cycles(graph: &Graph, issues: &mut Vec<GraphIssue>) -> bool {
    #[derive(Clone, Copy, PartialEq)]
    enum Mark {
        Open,
        Done,
    }

    let outgoing = graph.outgoing();
    let mut marks: HashMap<&str, Mark> = HashMap::new();
    let mut on_cycle: HashSet<&str> = HashSet::new();

    for start in &graph.nodes {
        if marks.contains_key(start.id.as_str()) {
            continue;
        }

        // Each entry is a node and how many of its edges were followed already...
        let mut path: Vec<(&str, usize)> = vec![(start.id.as_str(), 0)];
        marks.insert(start.id.as_str(), Mark::Open);

        while let Some((id, followed)) = path.last().copied() {
            let next = outgoing.get(id).and_then(|edges| edges.get(followed));

            let Some(edge) = next else {
                marks.insert(id, Mark::Done);
                path.pop();
                continue;
            };

            if let Some(last) = path.last_mut() {
                last.1 += 1;
            }

            let target = edge.target.as_str();
            match marks.get(target) {
                Some(Mark::Open) => {
                    // Everything on the path from the target back to itself is in the loop...
                    let start = path.iter().position(|(id, _)| *id == target).unwrap_or(0);
                    on_cycle.extend(path[start..].iter().map(|(id, _)| *id));
                }
                Some(Mark::Done) => {}
                None if graph.node(target).is_some() => {
                    marks.insert(target, Mark::Open);
                    path.push((target, 0));
                }
                None => {}
            }
        }
    }

    for node in graph.nodes.iter().filter(|node| on_cycle.contains(node.id.as_str())) {
        issues.push(GraphIssue::node(node, "cycle"));
    }

    !on_cycle.is_empty()
}

fn reachability(graph: &Graph, trigger: &Node, has_cycle: bool, issues: &mut Vec<GraphIssue>) {
    let outgoing = graph.outgoing();
    let mut depths: HashMap<&str, usize> = HashMap::from([(trigger.id.as_str(), 1)]);
    let mut queue = vec![trigger.id.as_str()];

    // Without cycles every pass deepens a node at most once per path, so this ends; with one, a visit each is enough.
    while let Some(id) = queue.pop() {
        let depth = depths[id];

        for edge in outgoing.get(id).into_iter().flatten() {
            let target = edge.target.as_str();
            let known = depths.get(target).copied();

            if graph.node(target).is_none() || known.is_some_and(|known| has_cycle || known > depth) {
                continue;
            }

            depths.insert(target, depth + 1);
            queue.push(target);
        }
    }

    for node in &graph.nodes {
        let is_other_trigger = node.kind().is_some_and(NodeKind::is_trigger) && node.id != trigger.id;

        if !depths.contains_key(node.id.as_str()) && !is_other_trigger {
            issues.push(GraphIssue::node(node, "unreachable"));
        }
    }

    if !has_cycle && depths.values().any(|depth| *depth > MAX_DEPTH) {
        issues.push(GraphIssue::graph("too_deep").with("max", MAX_DEPTH));
    }

    let acts = graph.nodes.iter().any(|node| {
        depths.contains_key(node.id.as_str()) && node.kind().is_some_and(|kind| kind.category() == NodeCategory::Action)
    });

    if !acts {
        issues.push(GraphIssue::graph("no_actions"));
    }
}

fn content(
    node: &Node,
    kind: NodeKind,
    config: &Config,
    trigger: Option<NodeKind>,
    references: &References,
    issues: &mut Vec<GraphIssue>,
) {
    if let (Some(allowed), Some(trigger)) = (kind.needs_trigger(), trigger)
        && !allowed.contains(&trigger)
    {
        issues.push(
            GraphIssue::node(node, "invalid_config")
                .with("detail", "trigger")
                .with("trigger", trigger.name()),
        );
    }

    let invalid = |detail: &str| GraphIssue::node(node, "invalid_config").with("detail", detail);

    match config {
        Config::Trigger { scope } => {
            if kind.event().is_some_and(EventType::is_about_service) && !scope.fits_services() {
                issues.push(invalid("scope").with("scope", scope.kind()));
            }

            self::scope(node, scope, references, issues);
        }
        Config::Condition(condition) => self::condition(node, condition, trigger, references, issues),
        Config::Delay(delay) => {
            if !(1..=LONGEST_DELAY).contains(&delay.seconds) {
                issues.push(invalid("seconds").with("min", 1).with("max", LONGEST_DELAY));
            }
        }
        Config::WaitForResolve(wait) => {
            if wait.timeout_seconds > LONGEST_WAIT {
                issues.push(invalid("timeout_seconds").with("min", 0).with("max", LONGEST_WAIT));
            }
        }
        Config::Notify(notify) => {
            targets(node, &notify.targets, references, issues);
            message(node, notify.message.as_ref(), trigger, issues);
        }
        Config::NotifyAlerted(notify) => message(node, notify.message.as_ref(), trigger, issues),
        Config::NotifySubscribers => {}
        Config::Remind(remind) => {
            targets(node, &remind.targets, references, issues);
            message(node, remind.message.as_ref(), trigger, issues);

            if remind
                .interval_seconds
                .is_some_and(|seconds| !(SHORTEST_REMINDER..=LONGEST_DELAY).contains(&seconds))
            {
                issues.push(
                    invalid("interval_seconds")
                        .with("min", SHORTEST_REMINDER)
                        .with("max", LONGEST_DELAY),
                );
            }

            if remind.max_times == Some(0) {
                issues.push(invalid("max_times").with("min", 1));
            }
        }
    }
}

fn scope(node: &Node, scope: &Scope, references: &References, issues: &mut Vec<GraphIssue>) {
    let known = match scope {
        Scope::All => return,
        Scope::Monitor { .. } => &references.monitors,
        Scope::Group { .. } => &references.groups,
        Scope::Tag { .. } => &references.tags,
        Scope::Environment { .. } => &references.environments,
        Scope::Service { .. } => &references.services,
    };

    if scope.ids().is_empty() {
        issues.push(GraphIssue::node(node, "empty_scope"));
    }

    unknown(node, scope.kind(), scope.ids(), known, issues);
}

fn targets(node: &Node, targets: &Targets, references: &References, issues: &mut Vec<GraphIssue>) {
    let Targets::Channels { channel_ids } = targets else {
        return;
    };

    if channel_ids.is_empty() {
        issues.push(GraphIssue::node(node, "missing_targets"));
    }

    for id in channel_ids {
        let code = match (
            references.channels.contains(id),
            references.disabled_channels.contains(id),
        ) {
            (false, _) => "unknown_channel",
            (true, true) => "disabled_channel",
            (true, false) => continue,
        };

        issues.push(GraphIssue::node(node, code).with("id", id.to_string()));
    }
}

fn unknown(node: &Node, kind: &'static str, ids: &[Uuid], known: &HashSet<Uuid>, issues: &mut Vec<GraphIssue>) {
    for id in ids.iter().filter(|id| !known.contains(id)) {
        issues.push(
            GraphIssue::node(node, "invalid_config")
                .with("detail", kind)
                .with("id", id.to_string()),
        );
    }
}

fn message(node: &Node, message: Option<&MessageOverride>, trigger: Option<NodeKind>, issues: &mut Vec<GraphIssue>) {
    let (Some(message), Some(event)) = (message, trigger.and_then(NodeKind::event)) else {
        return;
    };

    let known = messages::variables(event);
    let texts = [message.title.as_deref(), message.body.as_deref()];

    for path in texts.into_iter().flatten().flat_map(messages::used) {
        if !known.iter().any(|variable| variable.path == path) {
            issues.push(GraphIssue::node(node, "unknown_variable").with("variable", path));
        }
    }
}

fn condition(
    node: &Node,
    condition: &Condition,
    trigger: Option<NodeKind>,
    references: &References,
    issues: &mut Vec<GraphIssue>,
) {
    let is_about_service = trigger
        .and_then(NodeKind::event)
        .is_some_and(EventType::is_about_service);

    if condition.rules.is_empty() {
        issues.push(GraphIssue::node(node, "empty_condition"));
    }

    for (index, rule) in condition.rules.iter().enumerate() {
        let invalid = |detail: &str| {
            GraphIssue::node(node, "invalid_config")
                .with("detail", detail)
                .with("rule", index)
        };

        if is_about_service && !rule.field.fits_services() {
            issues.push(invalid("field"));
            continue;
        }

        match (rule.field, rule.operator, &rule.value) {
            (ConditionField::DownForSeconds, ConditionOperator::Gte | ConditionOperator::Lte, value) => {
                if !matches!(value, ConditionValue::Number(seconds) if *seconds >= 0) {
                    issues.push(invalid("value"));
                }
            }
            (ConditionField::DownForSeconds, ..) | (_, ConditionOperator::Gte | ConditionOperator::Lte, _) => {
                issues.push(invalid("operator"));
            }
            (field, _, ConditionValue::List(values)) => {
                if values.is_empty() {
                    issues.push(invalid("value"));
                }

                listed(node, field, values, references, issues);
            }
            (_, _, ConditionValue::Number(_)) => issues.push(invalid("value")),
        }
    }
}

fn listed(
    node: &Node,
    field: ConditionField,
    values: &[String],
    references: &References,
    issues: &mut Vec<GraphIssue>,
) {
    let (kind, known) = match field {
        ConditionField::Monitor => ("monitor", &references.monitors),
        ConditionField::Group => ("group", &references.groups),
        ConditionField::Tag => ("tag", &references.tags),
        ConditionField::Environment => ("environment", &references.environments),
        ConditionField::Service => ("service", &references.services),
        ConditionField::MonitorKind => {
            for value in values {
                if serde_json::from_value::<ProbeKind>(json!(value)).is_err() {
                    issues.push(
                        GraphIssue::node(node, "invalid_config")
                            .with("detail", "monitor_kind")
                            .with("id", value.clone()),
                    );
                }
            }
            return;
        }
        ConditionField::DownForSeconds => return,
    };

    for value in values {
        if !value.parse::<Uuid>().is_ok_and(|id| known.contains(&id)) {
            issues.push(
                GraphIssue::node(node, "invalid_config")
                    .with("detail", kind)
                    .with("id", value.clone()),
            );
        }
    }
}
