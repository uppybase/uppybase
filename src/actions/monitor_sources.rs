//! Turns what other uptime tools export into this application's own import format.

use std::collections::HashMap;

use serde_json::{Value, json};

use crate::actions::heartbeats;
use crate::actions::monitor_transfer::Entry;

const METHODS: [&str; 6] = ["GET", "HEAD", "POST", "PUT", "PATCH", "DELETE"];
const DNS_RECORD_TYPES: [&str; 6] = ["A", "AAAA", "CNAME", "MX", "NS", "TXT"];

/// The `monitorList` of an Uptime Kuma 1.x backup. A group is not a monitor there; its members take its name as group.
pub fn uptime_kuma(entries: Vec<Value>) -> Vec<Entry> {
    let is_group = |entry: &Value| text(entry, &["type"]).as_deref() == Some("group");
    let groups: HashMap<i64, String> = entries
        .iter()
        .filter(|entry| is_group(entry))
        .filter_map(|entry| Some((entry.get("id")?.as_i64()?, text(entry, &["name"])?)))
        .collect();

    entries
        .iter()
        .filter(|entry| !is_group(entry))
        .map(|entry| converted(text(entry, &["name"]), kuma_monitor(entry, &groups)))
        .collect()
}

/// UptimeRobot monitors, either as its API's `getMonitors` returns them or as rows of its bulk upload sheet,
/// keyed by their lowercased column headers.
pub fn uptimerobot(entries: Vec<Value>) -> Vec<Entry> {
    entries
        .iter()
        .map(|entry| {
            converted(
                text(entry, &NAME).or_else(|| text(entry, &URL)),
                uptimerobot_monitor(entry),
            )
        })
        .collect()
}

fn converted(name: Option<String>, monitor: Result<Value, String>) -> Entry {
    match monitor {
        Ok(monitor) => Entry::Monitor(monitor),
        Err(problem) => Entry::Unsupported { name, problem },
    }
}

fn kuma_monitor(entry: &Value, groups: &HashMap<i64, String>) -> Result<Value, String> {
    let kind = text(entry, &["type"]).unwrap_or_else(|| "http".into());
    let host = text(entry, &["hostname"]).unwrap_or_default();

    let probe = match kind.as_str() {
        "http" | "keyword" => kuma_http(entry, kind == "keyword")?,
        "port" => json!({ "type": "tcp", "host": host, "port": number(entry, &["port"]).unwrap_or(0) }),
        "ping" => json!({ "type": "ping", "host": host }),
        "dns" => {
            let record_type = text(entry, &["dns_resolve_type"]).unwrap_or_else(|| "A".into());

            if !DNS_RECORD_TYPES.contains(&record_type.as_str()) {
                return Err(format!("{record_type} records cannot be checked."));
            }

            json!({ "type": "dns", "hostname": host, "record_type": record_type })
        }
        "push" => json!({ "type": "push", "grace_seconds": kuma_grace(entry) }),
        other => return Err(format!("Uptime Kuma's \"{other}\" monitors are not supported.")),
    };

    let is_push = kind == "push";
    let interval = number(entry, &["interval"])
        .unwrap_or(60)
        .clamp(20, longest_interval(is_push));
    // The retries of a push monitor say how long to wait for a late heartbeat, which is its grace period here.
    let retries = match is_push {
        true => 0,
        false => number(entry, &["maxretries"]).unwrap_or(0).clamp(0, 10),
    };
    let retry_interval = number(entry, &["retryInterval"])
        .filter(|_| retries > 0)
        .map(|seconds| seconds.clamp(10, 3600));
    // Uptime Kuma repeats an alert every so many failed checks; here that is a number of minutes.
    let reminder = number(entry, &["resendInterval"])
        .filter(|checks| *checks > 0)
        .map(|checks| ((checks * interval + 59) / 60).clamp(1, 10_080));
    let tags: Vec<Value> = entry
        .get("tags")
        .and_then(Value::as_array)
        .map(|tags| {
            let mut names: Vec<String> = tags.iter().filter_map(|tag| text(tag, &["name"])).collect();
            names.dedup();

            names.into_iter().map(|name| json!({ "name": name })).collect()
        })
        .unwrap_or_default();
    let group = entry
        .get("parent")
        .and_then(Value::as_i64)
        .and_then(|id| groups.get(&id));

    Ok(json!({
        "name": text(entry, &["name"]).unwrap_or_default(),
        "probe": probe,
        "interval_seconds": interval,
        "timeout_seconds": timeout(number(entry, &["timeout"]), interval),
        "retries": retries,
        "retry_interval_seconds": retry_interval,
        "reminder_minutes": reminder,
        "inverted": flag(entry, "upsideDown").unwrap_or(false),
        "paused": !flag(entry, "active").unwrap_or(true),
        "tags": tags,
        "group": group,
        "push_token": text(entry, &["pushToken"]).filter(|_| is_push),
    }))
}

/// How long Uptime Kuma waits for a heartbeat that is late before it calls the monitor down.
fn kuma_grace(entry: &Value) -> Option<i64> {
    let retries = number(entry, &["maxretries"]).filter(|retries| *retries > 0)?;
    let apart = number(entry, &["retryInterval"]).unwrap_or(60);

    Some(
        retries
            .saturating_mul(apart)
            .clamp((*heartbeats::GRACE.start()).into(), (*heartbeats::GRACE.end()).into()),
    )
}

/// Jobs that report in themselves may do so far less often than something is checked.
fn longest_interval(is_push: bool) -> i64 {
    if is_push {
        heartbeats::LONGEST_INTERVAL.into()
    } else {
        86_400
    }
}

fn kuma_http(entry: &Value, has_keyword: bool) -> Result<Value, String> {
    let method = text(entry, &["method"]).unwrap_or_else(|| "GET".into()).to_uppercase();

    if !METHODS.contains(&method.as_str()) {
        return Err(format!("The {method} method is not supported."));
    }

    // Uptime Kuma keeps the headers as the text of a JSON object.
    let headers: Vec<Value> = match text(entry, &["headers"]) {
        None => Vec::new(),
        Some(headers) => serde_json::from_str::<HashMap<String, Value>>(&headers)
            .map_err(|_| "The headers are not a JSON object.".to_string())?
            .into_iter()
            .map(|(name, value)| json!({ "name": name, "value": as_text(&value) }))
            .collect(),
    };

    let auth = match (
        text(entry, &["authMethod"]).as_deref(),
        text(entry, &["basic_auth_user"]),
    ) {
        (None | Some("basic"), Some(username)) => json!({
            "type": "basic",
            "username": username,
            "password": text(entry, &["basic_auth_pass"]).unwrap_or_default(),
        }),
        (None | Some("basic"), None) => Value::Null,
        (Some(method), _) => return Err(format!("Logging in with \"{method}\" is not supported.")),
    };

    Ok(json!({
        "type": "http",
        "url": text(entry, &["url"]).unwrap_or_default(),
        "method": method,
        "headers": headers,
        "body": text(entry, &["body"]),
        "auth": auth,
        "accepted_statuses": entry.get("accepted_statuscodes").filter(|codes| codes.is_array()).cloned().unwrap_or_else(|| json!([])),
        "ignore_tls_errors": flag(entry, "ignoreTls").unwrap_or(false),
        "max_redirects": number(entry, &["maxredirects"]).map(|limit| limit.clamp(0, 20)),
        "keyword": text(entry, &["keyword"]).filter(|_| has_keyword),
        "keyword_absent": has_keyword && flag(entry, "invertKeyword").unwrap_or(false),
    }))
}

const NAME: [&str; 3] = ["friendly_name", "friendly name", "name"];
const URL: [&str; 4] = ["url", "url/ip", "url / ip", "ip"];

fn uptimerobot_monitor(entry: &Value) -> Result<Value, String> {
    let url = text(entry, &URL).unwrap_or_default();
    let kind = text(entry, &["type"]).unwrap_or_else(|| "http".into()).to_lowercase();

    let probe = match kind.as_str() {
        "1" | "http" | "https" | "http(s)" => uptimerobot_http(entry, &url, false),
        "2" | "keyword" => uptimerobot_http(entry, &url, true),
        "3" | "ping" => json!({ "type": "ping", "host": host_of(&url) }),
        "4" | "port" => {
            let port = number(entry, &["port"]).or_else(|| {
                // Without a port of its own, a port monitor checks the well-known port of its service.
                match text(entry, &["sub_type", "sub type"])?.as_str() {
                    "1" => Some(80),
                    "2" => Some(443),
                    "3" => Some(21),
                    "4" => Some(25),
                    "5" => Some(110),
                    "6" => Some(143),
                    _ => None,
                }
            });

            json!({ "type": "tcp", "host": host_of(&url), "port": port.unwrap_or(0) })
        }
        "5" | "heartbeat" => json!({ "type": "push" }),
        other => return Err(format!("UptimeRobot's \"{other}\" monitors are not supported.")),
    };

    let interval = number(entry, &["interval"])
        .unwrap_or(300)
        .clamp(20, longest_interval(matches!(kind.as_str(), "5" | "heartbeat")));
    let tags: Vec<Value> = text(entry, &["tags"])
        .map(|tags| {
            tags.split(';')
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .map(|name| json!({ "name": name }))
                .collect()
        })
        .unwrap_or_default();

    Ok(json!({
        "name": text(entry, &NAME).unwrap_or_else(|| url.clone()),
        "probe": probe,
        "interval_seconds": interval,
        "timeout_seconds": timeout(number(entry, &["timeout"]), interval),
        "paused": text(entry, &["status"]).as_deref() == Some("0"),
        "tags": tags,
    }))
}

fn uptimerobot_http(entry: &Value, url: &str, has_keyword: bool) -> Value {
    let url = if url.is_empty() || url.contains("://") {
        url.to_string()
    } else {
        format!("https://{url}")
    };
    let auth = match text(entry, &["http_username"]) {
        Some(username) => json!({
            "type": "basic",
            "username": username,
            "password": text(entry, &["http_password"]).unwrap_or_default(),
        }),
        None => Value::Null,
    };
    // UptimeRobot says when to raise the alarm: type 1 when the keyword exists, type 2 when it does not.
    let alerts_when_found = text(entry, &["keyword_type", "keyword type"])
        .map(|kind| kind.to_lowercase())
        .is_some_and(|kind| kind == "1" || (kind.contains("exist") && !kind.contains("not")));

    json!({
        "type": "http",
        "url": url,
        "auth": auth,
        "keyword": text(entry, &["keyword_value", "keyword value"]).filter(|_| has_keyword),
        "keyword_absent": has_keyword && alerts_when_found,
    })
}

// A ping or port monitor may be written as an address; only its host is checked.
fn host_of(url: &str) -> String {
    let host = url.split_once("://").map_or(url, |(_, rest)| rest);

    host.split(['/', '?']).next().unwrap_or_default().to_string()
}

// The other tools allow longer timeouts than a check here may take.
fn timeout(seconds: Option<i64>, interval: i64) -> i64 {
    seconds.unwrap_or(10).clamp(1, 60.min(interval - 1))
}

/// The first of the fields that holds something, as trimmed text. Numbers count, as a sheet and an API write them differently.
fn text(entry: &Value, keys: &[&str]) -> Option<String> {
    keys.iter()
        .filter_map(|key| entry.get(key))
        .filter_map(as_text)
        .map(|text| text.trim().to_string())
        .find(|text| !text.is_empty())
}

fn as_text(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

fn number(entry: &Value, keys: &[&str]) -> Option<i64> {
    text(entry, keys)?
        .parse::<f64>()
        .ok()
        .map(|number| number.round() as i64)
}

// Older exports write a flag as 0 or 1.
fn flag(entry: &Value, key: &str) -> Option<bool> {
    match entry.get(key)? {
        Value::Bool(flag) => Some(*flag),
        Value::Number(number) => Some(number.as_i64() != Some(0)),
        _ => None,
    }
}
