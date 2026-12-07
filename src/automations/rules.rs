use laravel::db;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::automations::catalog::NodeKind;
use crate::automations::graph::{Graph, Scope, Targets};
use crate::automations::templates::{Chain, LONGEST_WAIT};

/// A quick rule: the common alerting choices as a form, saved as a flow with a generated graph.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, db::Json)]
pub struct RuleForm {
    pub name: String,
    pub scope: Scope,
    pub targets: Targets,
    /// Waits this long before the first alert; 0 sends at once.
    pub delay_seconds: u32,
    /// `None` turns reminders off.
    pub remind_every_seconds: Option<u32>,
    pub remind_max: Option<u32>,
    /// Also tells the channels that were alerted when the monitor is up again.
    pub notify_recovery: bool,
    pub escalate: Option<Escalation>,
}

/// Still down after `after_seconds`: these targets hear of it too.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Escalation {
    pub after_seconds: u32,
    pub targets: Targets,
}

impl Default for RuleForm {
    fn default() -> Self {
        Self {
            name: String::new(),
            scope: Scope::All,
            targets: Targets::MonitorChannels,
            delay_seconds: 0,
            remind_every_seconds: None,
            remind_max: None,
            notify_recovery: true,
            escalate: None,
        }
    }
}

impl RuleForm {
    /// A rule that announces recoveries must outlive the incident's end to do so.
    pub fn stops_on_resolve(&self) -> bool {
        !self.notify_recovery
    }

    /// The graph the form stands for. Node ids are fixed, so the form's errors can point at its fields.
    pub fn graph(&self) -> Graph {
        let mut chain = Chain::default();
        let notify = |targets: &Targets| Some(json!({ "targets": targets, "message": null }));
        let remind = |targets: &Targets, every: u32, max: Option<u32>| {
            Some(json!({ "targets": targets, "interval_seconds": every, "max_times": max, "message": null }))
        };
        let wait = |seconds: u32| Some(json!({ "timeout_seconds": seconds }));

        chain.add("trigger", NodeKind::MonitorDown, Some(json!({ "scope": self.scope })));

        if self.delay_seconds > 0 {
            chain.add("delay", NodeKind::Delay, Some(json!({ "seconds": self.delay_seconds })));
        }

        chain.add("notify", NodeKind::Notify, notify(&self.targets));

        let Some(escalation) = &self.escalate else {
            if let Some(every) = self.remind_every_seconds {
                chain.add(
                    "remind",
                    NodeKind::Remind,
                    remind(&self.targets, every, self.remind_max),
                );
            }

            if self.notify_recovery {
                chain.add("wait", NodeKind::WaitForResolve, wait(LONGEST_WAIT));
                chain.branch("resolved");
                chain.add("recovered", NodeKind::NotifyAlerted, None);
            }

            return chain.into_graph();
        };

        // Nodes run one after another, so the reminders due before the escalation come first and the
        // wait covers what is left of the time...
        let before = self
            .remind_every_seconds
            .map(|every| escalation.after_seconds / every.max(1))
            .map(|times| self.remind_max.map_or(times, |max| times.min(max)))
            .unwrap_or(0);
        let reminded_for = before * self.remind_every_seconds.unwrap_or(0);

        if let (Some(every), true) = (self.remind_every_seconds, before > 0) {
            chain.add("remind", NodeKind::Remind, remind(&self.targets, every, Some(before)));
        }

        chain.add(
            "wait",
            NodeKind::WaitForResolve,
            wait(escalation.after_seconds.saturating_sub(reminded_for)),
        );
        chain.branch("timeout");
        chain.add("escalate", NodeKind::Notify, notify(&escalation.targets));

        let after = self.remind_max.map(|max| max.saturating_sub(before));

        if let (Some(every), true) = (self.remind_every_seconds, after != Some(0)) {
            chain.add("remind_more", NodeKind::Remind, remind(&self.targets, every, after));
        }

        if self.notify_recovery {
            chain.add("wait_more", NodeKind::WaitForResolve, wait(LONGEST_WAIT));
            chain.branch("resolved");
            chain.add("recovered", NodeKind::NotifyAlerted, None);
            chain.connect("wait", "resolved", "recovered");
            chain.shift("recovered", 320.0);
        }

        chain.into_graph()
    }
}
