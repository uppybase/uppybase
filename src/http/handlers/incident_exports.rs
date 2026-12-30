use laravel::prelude::*;

use crate::http::handlers::incidents::IndexQuery;
use crate::http::handlers::log_exports::cell;
use crate::models::{Incident, ReportedStatus};

/// More than anyone reads, and little enough to build in memory.
const LIMIT: u64 = 50_000;

/// The incidents as a spreadsheet, narrowed by the same filters as the page.
pub async fn show(Query(query): Query<IndexQuery>) -> laravel::Result<Response> {
    let incidents = query.filters().await?.incidents().limit(LIMIT).get().await?;
    let file_name = format!("uppybase-incidents-{}.csv", laravel::now().strftime("%Y-%m-%d"));

    Ok(csv(&incidents)
        .with_headers([
            ("content-type", "text/csv; charset=utf-8".to_string()),
            ("content-disposition", format!("attachment; filename=\"{file_name}\"")),
        ])
        .into_response())
}

fn csv(incidents: &[Incident]) -> String {
    let mut body = String::from("monitor,target,cause,started_at,resolved_at,duration_seconds,service,reported_as\r\n");

    for incident in incidents {
        let duration = incident
            .resolved_at
            .map(|resolved_at| (resolved_at.as_second() - incident.started_at.as_second()).to_string());
        let monitor = incident.monitor.as_ref();
        let fields = [
            monitor.map(|monitor| monitor.name.clone()).unwrap_or_default(),
            monitor.and_then(|monitor| monitor.probe.target()).unwrap_or_default(),
            incident.cause.clone().unwrap_or_default(),
            incident.started_at.to_string(),
            incident.resolved_at.map(|at| at.to_string()).unwrap_or_default(),
            duration.unwrap_or_default(),
            incident
                .service
                .as_ref()
                .map(|service| service.name.clone())
                .unwrap_or_default(),
            // Degraded is no downtime, so whoever adds up the durations has to leave those out...
            match incident.reported_as {
                Some(ReportedStatus::Degraded) => "degraded",
                Some(ReportedStatus::Down) => "down",
                None => "",
            }
            .to_owned(),
        ];

        body.push_str(&fields.map(|field| cell(&field)).join(","));
        body.push_str("\r\n");
    }

    body
}
