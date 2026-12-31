//! Which channels a flow would alert, without running it: for the alerts of a run that was turned away.

use std::collections::HashSet;

use crate::automations::effects;
use crate::automations::graph::{Config, Graph, Remind};
use crate::automations::runtime::Traits;
use crate::automations::subject::Subject;
use crate::models::NotificationChannel;

/// The channels the flow would alert if the trouble lasted, each once, with the first node that sends to it.
pub async fn channels(graph: &Graph, subject: &Subject) -> laravel::Result<Vec<(String, NotificationChannel)>> {
    let Some((trigger, ..)) = graph.trigger() else {
        return Ok(Vec::new());
    };
    let traits = Traits::of(subject).await?;
    let mut pending = vec![(trigger, 0)];
    let mut visited = HashSet::new();
    let mut reached: Vec<(String, NotificationChannel)> = Vec::new();

    while let Some((node, down_for)) = pending.pop() {
        if !visited.insert(node.id.as_str()) {
            continue;
        }
        let Some(config) = node.kind().and_then(|kind| kind.parse(node).ok()) else {
            continue;
        };

        let (handle, waited) = match &config {
            Config::Condition(condition) if traits.meet(condition, down_for) => ("true", 0),
            Config::Condition(_) => ("false", 0),
            Config::Delay(delay) => ("next", delay.seconds),
            Config::WaitForResolve(wait) => ("timeout", wait.timeout_seconds),
            Config::Remind(_) => ("done", 0),
            _ => ("next", 0),
        };
        let targets = match &config {
            Config::Notify(notify) => Some(&notify.targets),
            Config::Remind(remind) if reminds_about(remind, subject) => Some(&remind.targets),
            _ => None,
        };

        if let Some(targets) = targets {
            for channel in effects::channels(targets, subject).await? {
                if !reached.iter().any(|(_, known)| known.id == channel.id) {
                    reached.push((node.id.clone(), channel));
                }
            }
        }

        pending.extend(
            graph
                .targets(&node.id, handle)
                .into_iter()
                .rev()
                .map(|target| (target, down_for + i64::from(waited))),
        );
    }

    // In the order `effects::channels` gives them, whichever node came first.
    reached.sort_by_key(|(_, channel)| channel.id);

    Ok(reached)
}

fn reminds_about(remind: &Remind, subject: &Subject) -> bool {
    remind.interval_seconds.is_some()
        || subject
            .monitors()
            .iter()
            .any(|monitor| monitor.reminder_minutes.is_some())
}
