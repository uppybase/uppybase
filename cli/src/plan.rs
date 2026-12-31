//! Shows what the server worked out. Kinds and actions uppy does not know are printed as they are.

use serde_json::Value;

use crate::console::{self, Color};

const WIDEST_VALUE: usize = 100;

pub fn show(answer: &Value) {
    let items = answer["items"].as_array().map(Vec::as_slice).unwrap_or_default();
    let shown: Vec<&Value> = items.iter().filter(|item| item["action"] != "unchanged").collect();
    let width = |field: &str| {
        shown
            .iter()
            .map(|item| text(item, field).chars().count())
            .max()
            .unwrap_or(0)
    };
    let (actions, kinds, keys) = (width("action"), width("kind"), width("key").min(40));

    for item in &shown {
        let action = text(item, "action");
        let (symbol, color) = look(action);
        let line = format!(
            "  {symbol} {action:actions$}  {:kinds$}  {:keys$}  {}",
            text(item, "kind"),
            text(item, "key"),
            text(item, "name"),
        );

        match color {
            Some(color) => console::print_in(color, line.trim_end()),
            None => console::print(line.trim_end()),
        }
        details(item, action)
            .iter()
            .for_each(|detail| console::print(&format!("      {detail}")));
    }

    if !shown.is_empty() {
        console::print("");
    }
    console::print(&summary(answer));

    let not_compared = items
        .iter()
        .filter(|item| {
            item["secrets_not_compared"]
                .as_array()
                .is_some_and(|fields| !fields.is_empty())
        })
        .count();
    if not_compared > 0 {
        console::print(&format!(
            "The secrets of {not_compared} were not compared, so applying may change more."
        ));
    }
}

pub fn warnings(answer: &Value) {
    for warning in answer["warnings"].as_array().into_iter().flatten() {
        let about = match (warning["kind"].as_str(), warning["key"].as_str()) {
            (Some(kind), Some(key)) => format!("{kind} {key}: "),
            _ => String::new(),
        };
        console::warn(&format!("{about}{}", text(warning, "message")));
    }
}

/// How many the server would delete for good.
pub fn deletions(answer: &Value) -> usize {
    answer["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|item| item["action"] == "delete")
        .count()
}

pub fn summary(answer: &Value) -> String {
    let is_applied = answer["applied"] == true;
    let counts = answer["summary"].as_object();
    let mut parts = Vec::new();

    for (name, count) in counts.into_iter().flatten() {
        let count = count.as_u64().unwrap_or(0);
        let part = match (name.as_str(), is_applied) {
            ("unchanged", _) => format!("{count} unchanged"),
            _ if count == 0 => continue,
            ("create", false) => format!("{count} to create"),
            ("create", true) => format!("{count} created"),
            ("update", false) => format!("{count} to update"),
            ("update", true) => format!("{count} updated"),
            ("prune", false) => format!("{count} to prune"),
            ("prune", true) => format!("{count} pruned"),
            ("orphaned", _) => format!("{count} no longer in the files"),
            (other, _) => format!("{count} {other}"),
        };
        parts.push(part);
    }

    match (answer["changed"] == true, is_applied) {
        (false, _) => format!("Nothing to change: {}.", parts.join(", ")),
        (true, false) => format!("Plan: {}.", parts.join(", ")),
        (true, true) => format!("Applied: {}.", parts.join(", ")),
    }
}

fn look(action: &str) -> (char, Option<Color>) {
    match action {
        "create" => ('+', Some(Color::Green)),
        "update" => ('~', Some(Color::Yellow)),
        "delete" => ('-', Some(Color::Red)),
        "pause" | "unpublish" | "disable" => ('!', Some(Color::Red)),
        "orphaned" | "keep" | "pruned_before" => ('?', None),
        _ => ('*', None),
    }
}

fn details(item: &Value, action: &str) -> Vec<String> {
    let mut details: Vec<String> = match (action, item["kind"].as_str()) {
        // What a new item holds is in the files, right next to this plan.
        ("create", _) => Vec::new(),
        ("delete", Some("monitor")) => vec!["with its history".into()],
        ("delete", Some("status_page")) => vec!["with its subscribers".into()],
        ("orphaned", _) => vec!["no longer in the files; left as it is".into()],
        ("pruned_before", _) => vec!["no longer in the files; switched off by an earlier run".into()],
        _ => item["changes"].as_array().into_iter().flatten().map(change).collect(),
    };

    if let Some(reason) = item["reason"].as_str() {
        details.push(match reason {
            "still_used" => "still used by something outside these files".into(),
            other => other.to_owned(),
        });
    }

    details
}

fn change(change: &Value) -> String {
    let field = text(change, "field");

    if change["secret"] == true {
        return format!("{field}: changed (secret)");
    }

    format!("{field}: {} -> {}", value(&change["from"]), value(&change["to"]))
}

fn value(value: &Value) -> String {
    let text = match value {
        Value::Null => "none".into(),
        value => console::compact(value),
    };

    if text.chars().count() <= WIDEST_VALUE {
        return text;
    }

    text.chars().take(WIDEST_VALUE).chain("...".chars()).collect()
}

fn text<'v>(item: &'v Value, field: &str) -> &'v str {
    item[field].as_str().unwrap_or_default()
}
