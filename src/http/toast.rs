use laravel::inertia;
use serde_json::{Value, json};

use crate::actions::monitor_selections::{Outcome, Refusal};
use crate::models::Monitor;

/// Flashes a one-time message for the next page. The frontend translates `key`, so no wording lives here.
pub fn success(key: &str, name: &str) -> laravel::Result<()> {
    flash("success", key, name, None)
}

/// Something neutral happened that is worth confirming.
pub fn info(key: &str, name: &str) -> laravel::Result<()> {
    flash("info", key, name, None)
}

/// The action worked, but leaves things in a state the person should be aware of.
pub fn warning(key: &str, name: &str) -> laravel::Result<()> {
    flash("warning", key, name, None)
}

pub fn error(key: &str, name: &str, detail: impl ToString) -> laravel::Result<()> {
    flash("error", key, name, Some(detail.to_string()))
}

/// What an import file brought in, when it held services next to its monitors.
pub fn imported(monitors: usize, services: usize) -> laravel::Result<()> {
    inertia::flash(
        "toast",
        json!({
            "kind": "success",
            "key": "monitors_and_services_imported",
            "name": monitors.to_string(),
            "services": services,
            "detail": null,
        }),
    )
}

/// What came of a change to many monitors, with those it left alone and why.
pub fn outcome(key: &str, outcome: &Outcome) -> laravel::Result<()> {
    let mut skipped: Vec<(Refusal, Vec<&Monitor>)> = Vec::new();
    for (refusal, monitor) in &outcome.refused {
        match skipped.iter_mut().find(|(known, _)| known == refusal) {
            Some((_, monitors)) => monitors.push(monitor),
            None => skipped.push((*refusal, vec![monitor])),
        }
    }
    let skipped: Vec<Value> = skipped
        .into_iter()
        .map(|(reason, monitors)| {
            let shown: Vec<Value> = monitors
                .iter()
                .take(SHOWN)
                .map(|monitor| json!({ "id": monitor.id, "name": monitor.name }))
                .collect();

            json!({ "reason": reason, "count": monitors.len(), "monitors": shown })
        })
        .collect();
    let kind = match (outcome.changed.is_empty(), skipped.is_empty() && outcome.silenced == 0) {
        (_, false) => "warning",
        (true, true) => "info",
        (false, true) => "success",
    };

    inertia::flash(
        "toast",
        json!({
            "kind": kind,
            "key": key,
            "name": outcome.changed.len().to_string(),
            "detail": null,
            "unchanged": outcome.unchanged,
            "silenced": outcome.silenced,
            "skipped": skipped,
        }),
    )
}

/// As many skipped monitors as someone would look through one by one.
const SHOWN: usize = 50;

fn flash(kind: &str, key: &str, name: &str, detail: Option<String>) -> laravel::Result<()> {
    inertia::flash(
        "toast",
        json!({ "kind": kind, "key": key, "name": name, "detail": detail }),
    )
}
