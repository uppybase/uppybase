use laravel::prelude::*;
use serde::{Deserialize, Serialize};

use crate::actions::logs::{self, Event};
use crate::http::handlers::logs::IndexQuery;
use crate::models::LogEntry;

/// More than anyone reads, and little enough to build in memory.
const LIMIT: u64 = 50_000;

#[laravel::query]
pub struct ExportQuery {
    format: Option<Format>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum Format {
    #[default]
    Csv,
    Ndjson,
}

/// The log as a file, narrowed by the same filters as the page.
pub async fn show(Query(filters): Query<IndexQuery>, Query(export): Query<ExportQuery>) -> laravel::Result<Response> {
    let format = export.format.unwrap_or_default();
    let entries = filters.entries().limit(LIMIT).get().await?;

    logs::record(Event::LogDownloaded)
        .with("format", format)
        .with("count", entries.len())
        .await?;

    let (body, extension, content_type) = match format {
        Format::Csv => (csv(&entries), "csv", "text/csv; charset=utf-8"),
        Format::Ndjson => (ndjson(&entries)?, "ndjson", "application/x-ndjson; charset=utf-8"),
    };
    let file_name = format!("uppybase-log-{}.{extension}", laravel::now().strftime("%Y-%m-%d"));

    Ok(body
        .with_headers([
            ("content-type", content_type.to_string()),
            ("content-disposition", format!("attachment; filename=\"{file_name}\"")),
        ])
        .into_response())
}

fn ndjson(entries: &[LogEntry]) -> laravel::Result<String> {
    let mut body = String::new();

    for entry in entries {
        body.push_str(&serde_json::to_string(entry)?);
        body.push('\n');
    }

    Ok(body)
}

fn csv(entries: &[LogEntry]) -> String {
    let mut body = String::from("time,level,category,event,actor_kind,actor,subject_kind,subject,ip,details\r\n");

    for entry in entries {
        let details = match entry.context.as_object() {
            Some(context) if context.is_empty() => String::new(),
            _ => entry.context.to_string(),
        };
        let fields = [
            entry.created_at.to_string(),
            name_of(&entry.level),
            name_of(&entry.category),
            entry.event.clone(),
            name_of(&entry.actor_kind),
            entry.actor_name.clone().unwrap_or_default(),
            entry.subject_kind.clone().unwrap_or_default(),
            entry.subject_name.clone().unwrap_or_default(),
            entry.ip.clone().unwrap_or_default(),
            details,
        ];

        body.push_str(&fields.map(|field| cell(&field)).join(","));
        body.push_str("\r\n");
    }

    body
}

/// An enum the way it is stored and shown everywhere else, such as `api_key`.
fn name_of(value: &impl Serialize) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_default()
}

pub fn cell(value: &str) -> String {
    // A spreadsheet runs a cell that starts like a formula, and names here are whatever someone typed.
    let value = match value.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        true => format!("'{value}"),
        false => value.to_owned(),
    };

    match value.contains([',', '"', '\n', '\r']) {
        true => format!("\"{}\"", value.replace('"', "\"\"")),
        false => value,
    }
}
