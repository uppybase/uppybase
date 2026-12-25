use laravel::prelude::*;
use serde_json::{Value, json};

use crate::actions::heartbeats::{self, Report, Signal};
use crate::http::middleware::JobOutput;
use crate::models::Monitor;

const LONGEST_MESSAGE: usize = 500;

/// What a heartbeat may say in its address, named as Uptime Kuma does, so its scripts work here too.
#[laravel::query]
pub struct Told {
    /// Anything but `up` reports a failure.
    status: Option<String>,
    msg: Option<String>,
    /// How long the job took, in milliseconds.
    ping: Option<String>,
}

pub async fn store(Params(token): Params<String>, request: Request) -> laravel::Result<Json<Value>> {
    receive(&token, Report::of(Signal::Succeeded), &request).await
}

/// Takes in a report for the monitor with this token, along with what the request says about it.
pub async fn receive(token: &str, report: Report, request: &Request) -> laravel::Result<Json<Value>> {
    let monitor = Monitor::query()
        .filter(Monitor::push_token.eq(token))
        .first_or_fail()
        .await?;

    heartbeats::receive(monitor, told(report, request).await?).await?;

    Ok(Json(json!({ "ok": true })))
}

/// The report with what the request adds to it: a message, a run time, output.
pub async fn told(mut report: Report, request: &Request) -> laravel::Result<Report> {
    let told = request.query::<Told>().await?;

    if report.signal == Signal::Succeeded && told.status.is_some_and(|status| !status.eq_ignore_ascii_case("up")) {
        report.signal = Signal::Failed;
        // A script that says it is down and exits neatly did not fail with code 0.
        report.exit_code = None;
    }

    report.message = told
        .msg
        .map(|message| {
            message
                .replace('\0', "")
                .trim()
                .chars()
                .take(LONGEST_MESSAGE)
                .collect::<String>()
        })
        .filter(|message| !message.is_empty());
    report.took_ms = told
        .ping
        .and_then(|ping| ping.trim().parse::<f64>().ok())
        .filter(|ping| (0.0..1e12).contains(ping))
        .map(|ping| ping.round() as i64);
    report.output = request.extension::<JobOutput>().map(|output| output.0.clone());

    Ok(report)
}
