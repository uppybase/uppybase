use std::collections::BTreeMap;

use laravel::prelude::*;
use laravel::time::Timestamp;
use serde::Serialize;

use crate::actions::alerts::downtime;
use crate::automations::events::{EventType, Payload};
use crate::automations::graph::MessageOverride;
use crate::http::handlers::{monitors, services};
use crate::models::RecordedEvent;

/// A value a message may use, written as `{{ monitor.name }}`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct VariableDefinition {
    pub path: &'static str,
    /// What it might read, for previews.
    pub example: &'static str,
}

const fn variable(path: &'static str, example: &'static str) -> VariableDefinition {
    VariableDefinition { path, example }
}

const MONITOR: [VariableDefinition; 3] = [
    variable("monitor.name", "Shop API"),
    variable("monitor.target", "https://shop.example.com/health"),
    variable("monitor.url", "https://uppybase.example.com/monitors/0195"),
];

const SERVICE: [VariableDefinition; 4] = [
    variable("service.name", "Webshop"),
    variable("service.cause", "Database down"),
    variable("service.affected", "Checkout and Customer portal"),
    variable("service.url", "https://uppybase.example.com/services/0195"),
];

/// The variables the messages of a flow may use, set by the event its trigger starts on.
pub fn variables(event: EventType) -> Vec<VariableDefinition> {
    let own: &[VariableDefinition] = match event {
        EventType::MonitorDown | EventType::ServiceDown => &[
            variable("incident.cause", "Unexpected status 503"),
            variable("incident.started_at", "7 Dec 2026, 09:14 UTC"),
            variable("incident.duration", "12m"),
        ],
        EventType::MonitorUp | EventType::ServiceUp => &[
            variable("incident.cause", "Unexpected status 503"),
            variable("incident.started_at", "7 Dec 2026, 09:14 UTC"),
            variable("incident.resolved_at", "7 Dec 2026, 09:26 UTC"),
            variable("incident.duration", "12m"),
        ],
        EventType::CertificateExpiring | EventType::CertificateRenewed => &[
            variable("certificate.expires_at", "21 Dec 2026"),
            variable("certificate.days_left", "14"),
        ],
        EventType::ServiceDegraded | EventType::ServiceAtRisk => &[],
    };
    let subject: &[VariableDefinition] = if event.is_about_service() { &SERVICE } else { &MONITOR };

    subject.iter().chain(own).copied().collect()
}

/// What the variables read for one event, at `now`.
pub fn values(event: &RecordedEvent, now: Timestamp) -> BTreeMap<String, String> {
    let payload = Payload::of(event);
    let mut values = BTreeMap::new();
    let mut set = |path: &str, value: String| {
        values.insert(path.to_owned(), value);
    };

    if let Some(monitor) = &payload.monitor {
        set("monitor.name", monitor.name.clone());
        set("monitor.target", monitor.target.clone().unwrap_or_default());
    }

    if let Some(id) = event.monitor_id {
        set("monitor.url", route!(monitors::show, id).unwrap_or_default());
    }

    if let Some(service) = &payload.service {
        let cause = payload.incident.as_ref().and_then(|incident| incident.cause.clone());

        set("service.name", service.name.clone());
        set("service.cause", cause.unwrap_or_else(|| service.cause()));
        set("service.affected", service.affected_names());

        if let Some(id) = event.subject_id {
            set("service.url", route!(services::show, id).unwrap_or_default());
        }
    }

    if let Some(incident) = &payload.incident {
        set("incident.cause", incident.cause.clone().unwrap_or_default());
        set("incident.started_at", moment(incident.started_at));
        set(
            "incident.duration",
            downtime(incident.started_at, incident.resolved_at.unwrap_or(now)),
        );

        if let Some(resolved_at) = incident.resolved_at {
            set("incident.resolved_at", moment(resolved_at));
        }
    }

    if let Some(certificate) = &payload.certificate {
        let days = (certificate.expires_at.as_second() - now.as_second()).div_euclid(86_400);

        set(
            "certificate.expires_at",
            certificate.expires_at.strftime("%-d %b %Y").to_string(),
        );
        set("certificate.days_left", days.to_string());
    }

    values
}

/// The variables a text uses, as written between `{{` and `}}`.
pub fn used(text: &str) -> Vec<String> {
    let mut paths = Vec::new();
    let mut rest = text;

    while let Some(start) = rest.find("{{") {
        let after = &rest[start + 2..];
        let Some(end) = after.find("}}") else {
            break;
        };

        paths.push(after[..end].trim().to_owned());
        rest = &after[end + 2..];
    }

    paths
}

/// Fills a text's variables in. One without a value reads as nothing.
pub fn render(text: &str, values: &BTreeMap<String, String>) -> String {
    let mut rendered = String::with_capacity(text.len());
    let mut rest = text;

    while let Some(start) = rest.find("{{") {
        let after = &rest[start + 2..];
        let Some(end) = after.find("}}") else {
            break;
        };

        rendered.push_str(&rest[..start]);
        rendered.push_str(values.get(after[..end].trim()).map_or("", String::as_str));
        rest = &after[end + 2..];
    }

    rendered.push_str(rest);

    rendered
}

/// The parts of an override that say something, with their variables filled in.
pub fn overridden(
    message: Option<&MessageOverride>,
    values: &BTreeMap<String, String>,
) -> (Option<String>, Option<String>) {
    let part = |text: &Option<String>| {
        text.as_deref()
            .filter(|text| !text.trim().is_empty())
            .map(|text| render(text, values))
    };

    match message {
        Some(message) => (part(&message.title), part(&message.body)),
        None => (None, None),
    }
}

fn moment(at: Timestamp) -> String {
    at.strftime("%-d %b %Y, %H:%M UTC").to_string()
}
