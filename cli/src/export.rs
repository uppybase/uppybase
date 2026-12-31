//! `uppy export`: what is stored, as a file that `uppy apply` takes.

use std::time::Duration;

use serde_json::{Map, Value, json};

use crate::api::Server;
use crate::apply::too_old;
use crate::args::{Connection, ExportArgs, Output};
use crate::console;
use crate::failure::{FINE, Outcome};

const INDENT: usize = 2;

pub fn run(args: &ExportArgs, connection: &Connection) -> Outcome {
    let server = Server::connect(connection)?;
    let kinds = args.kinds.join(",");
    let mut query = match args.unmanaged {
        true => vec![("unmanaged", "true")],
        false => vec![("tool", args.tool.as_str()), ("scope", args.scope.as_str())],
    };
    if !kinds.is_empty() {
        query.push(("kinds", &kinds));
    }

    let answer = match server.get("/v1/configuration", &query, Duration::from_secs(150)) {
        Err(fault) if fault.status() == Some(404) => return Err(too_old(&server, "export")),
        answer => answer?,
    };
    let document = with_scope(&answer["document"], &args.scope);
    let notes = answer["notes"].as_array().map(Vec::as_slice).unwrap_or_default();

    match args.output {
        Output::Json => {
            console::print_json(&document.into());
            for note in notes {
                console::note(&format!(
                    "{} {}: {}",
                    text(note, "kind"),
                    text(note, "key"),
                    text(note, "message")
                ));
            }
        }
        Output::Text => console::print(yaml(&document, notes).trim_end()),
    }

    if args.unmanaged {
        console::note("Nothing manages these yet. Take them over with: uppy apply --adopt");
    } else if args.tool != "uppy" {
        console::note(&format!(
            "{} manages these. Take them over with: uppy apply --adopt=any",
            args.tool
        ));
    }

    Ok(FINE)
}

fn with_scope(document: &Value, scope: &str) -> Map<String, Value> {
    let mut result = Map::new();
    result.insert("version".into(), document.get("version").cloned().unwrap_or(json!(1)));
    result.insert("scope".into(), json!(scope));

    for (name, value) in document.as_object().into_iter().flatten() {
        if !matches!(name.as_str(), "version" | "managed_by") {
            result.insert(name.clone(), value.clone());
        }
    }

    result
}

fn yaml(document: &Map<String, Value>, notes: &[Value]) -> String {
    let mut text = String::new();
    let mut left: Vec<&Value> = notes.iter().collect();

    for (name, value) in document {
        match value {
            Value::Array(items) if !items.is_empty() => {
                text += &format!("\n{}:\n", scalar(name));
                for (at, item) in items.iter().enumerate() {
                    if at > 0 {
                        text.push('\n');
                    }
                    let (about, others): (Vec<&Value>, Vec<&Value>) =
                        left.into_iter().partition(|note| is_about(note, name, item));
                    left = others;
                    about.iter().for_each(|note| text += &comment(text_of(note), INDENT));
                    entry(&mut text, item, INDENT);
                }
            }
            value => field(&mut text, name, value, 0),
        }
    }

    let general: String = left
        .iter()
        .map(|note| {
            let about = format!("{} {}", self::text(note, "kind"), self::text(note, "key"));
            comment(&format!("{}: {}", about.trim(), text_of(note)), 0)
        })
        .collect();

    general + &text
}

/// Notes say `monitor`, the list is called `monitors`.
fn is_about(note: &Value, kind: &str, item: &Value) -> bool {
    let named = text(note, "kind");

    !named.is_empty() && (named == kind || kind.strip_suffix('s') == Some(named)) && note["key"] == item["key"]
}

fn text<'v>(note: &'v Value, field: &str) -> &'v str {
    note[field].as_str().unwrap_or_default()
}

fn text_of(note: &Value) -> &str {
    text(note, "message")
}

/// Every line of a note is a comment of its own, or a name with a line break in it could add fields to the file.
fn comment(message: &str, indent: usize) -> String {
    message
        .split(|character: char| character.is_control() || matches!(character, '\u{2028}' | '\u{2029}'))
        .map(|line| format!("{:indent$}# {line}\n", ""))
        .collect()
}

fn field(text: &mut String, name: &str, value: &Value, indent: usize) {
    *text += &format!("{:indent$}{}:", "", scalar(name));

    match value {
        Value::Object(fields) if !fields.is_empty() => {
            text.push('\n');
            for (name, value) in fields {
                field(text, name, value, indent + INDENT);
            }
        }
        Value::Array(items) if !items.is_empty() => {
            if items.iter().any(|item| item.is_object() || item.is_array()) {
                text.push('\n');
                items.iter().for_each(|item| entry(text, item, indent + INDENT));
            } else {
                let items: Vec<String> = items.iter().map(plain).collect();
                *text += &format!(" [{}]\n", items.join(", "));
            }
        }
        value => *text += &format!(" {}\n", plain(value)),
    }
}

/// One item of a list, with its first field right behind the dash.
fn entry(text: &mut String, item: &Value, indent: usize) {
    let Some(fields) = item.as_object().filter(|fields| !fields.is_empty()) else {
        *text += &format!("{:indent$}- {}\n", "", plain(item));
        return;
    };

    let mut lines = String::new();
    for (name, value) in fields {
        field(&mut lines, name, value, indent + INDENT);
    }
    *text += &format!("{:indent$}- {}", "", lines.trim_start());
}

/// Anything on one line. JSON is YAML as well.
fn plain(value: &Value) -> String {
    match value {
        Value::String(text) => scalar(text),
        value => value.to_string(),
    }
}

/// Text without quotes only where no YAML parser can take it for anything else: some read 12:30 as a number and `no` as
/// false.
fn scalar(text: &str) -> String {
    const WORDS: [&str; 11] = [
        "true", "false", "yes", "no", "on", "off", "y", "n", "null", "nan", "inf",
    ];
    let is_plain = text.starts_with(|first: char| first.is_ascii_alphabetic())
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b" _-./:@".contains(&byte))
        && !text.contains(": ")
        && !text.ends_with([':', ' '])
        && !WORDS.contains(&text.to_ascii_lowercase().as_str());

    if is_plain {
        return text.to_owned();
    }

    // JSON leaves a few characters alone that YAML takes for a line break or refuses.
    Value::from(text)
        .to_string()
        .chars()
        .map(|character| match character {
            '\u{7f}'..='\u{9f}' | '\u{2028}' | '\u{2029}' | '\u{feff}' | '\u{fffe}' | '\u{ffff}' => {
                format!("\\u{:04x}", character as u32)
            }
            character => character.to_string(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::tests::document;

    #[test]
    fn what_is_written_reads_back_the_same() {
        let stored = json!({
            "version": 1,
            "scope": "production",
            "monitors": [
                {"key": "a", "name": "yes", "tags": ["no", "12:30", "a: b", "a #b", "0755", "1e3", "~"], "group": null},
                {"key": "b", "probe": {
                    "type": "http", "url": "https://example.com/?a=1#b", "headers": [{"name": "X", "v": [[1, 2.5]]}, {}],
                    "body": "line\n  two\t\"quoted\" \\ \u{85}\u{2028}\u{feff}\u{7f}\u{1f600}",
                }},
            ],
            "services": [],
            "maintenance_windows": [{"key": "w", "recurrence": {"start_time": "12:30", "until": "2026-01-31"}, "x": {}}],
        });
        let notes = [
            json!({"kind": "monitor", "key": "b", "message": "a secret\nmonitors: []\u{85}x: 1"}),
            json!({"kind": "monitor", "key": "gone", "message": "general"}),
        ];

        let text = yaml(stored.as_object().unwrap(), &notes);

        assert!(text.contains("start_time: \"12:30\""), "{text}");
        assert!(
            text.contains("  # a secret\n  # monitors: []\n  # x: 1\n  - key: b\n"),
            "{text}"
        );
        assert!(text.starts_with("# monitor gone: general\n"), "{text}");
        let mut expected = stored;
        expected["managed_by"] = json!({"tool": "uppy", "scope": "production"});
        expected.as_object_mut().unwrap().shift_remove("scope");
        assert_eq!(Value::Object(document(&text).to_json()), expected);
    }
}
