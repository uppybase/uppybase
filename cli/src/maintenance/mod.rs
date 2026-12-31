//! `uppy maintenance`: the separate steps, and the requests that `run` makes as well.

mod keeper;
mod run;
mod signals;

use std::thread::sleep;
use std::time::Duration;

use serde_json::{Map, Value, json};

use crate::api::{Fault, Method, Server, segment};
use crate::apply::too_old;
use crate::args::{Connection, Covers, Described, MaintenanceCommand, Output, testing};
use crate::console;
use crate::failure::{FINE, Failure, Outcome};

const ATTEMPTS: u32 = 3;

pub fn run(command: MaintenanceCommand, connection: &Connection) -> Outcome {
    let (window, output) = match command {
        MaintenanceCommand::Run(args) => return run::run(args, connection),
        MaintenanceCommand::Start(args) => {
            let work = Work::new(connection, args.key, &args.covers, &args.described)?;
            let started = patiently(|| work.start(args.minutes, timeout()));
            (started.map_err(|fault| work.explain(fault))?, args.output)
        }
        MaintenanceCommand::Renew(args) => {
            let work = Work::known(connection, args.key)?;
            (patiently(|| work.renew(args.minutes, timeout()))?, args.output)
        }
        MaintenanceCommand::Finish(args) => {
            let work = Work::known(connection, args.key)?;
            (patiently(|| work.finish(timeout()))?, args.output)
        }
    };

    match output {
        Output::Json => console::print_json(&window),
        Output::Text => console::print(&describe(&window)),
    }

    Ok(FINE)
}

fn describe(window: &Value) -> String {
    let key = window["key"].as_str().unwrap_or_default();
    let ends_at = window["ends_at"].as_str().unwrap_or("an unknown time");

    match (window["active"].as_bool(), window["monitor_count"].as_u64()) {
        (Some(true), Some(1)) => format!("Maintenance {key} covers 1 monitor until {ends_at}."),
        (Some(true), Some(count)) => format!("Maintenance {key} covers {count} monitors until {ends_at}."),
        (Some(true), None) => format!("Maintenance {key} goes on until {ends_at}."),
        _ => format!("Maintenance {key} is over since {ends_at}."),
    }
}

/// How long one request may take.
fn timeout() -> Duration {
    testing("UPPY_TEST_TIMEOUT_MS").unwrap_or(Duration::from_secs(10))
}

/// Tries again when the server is away. All these requests can be repeated without doing something twice.
fn patiently(mut request: impl FnMut() -> Result<Value, Fault>) -> Result<Value, Fault> {
    let mut attempt = 1;

    loop {
        match request() {
            Err(fault) if fault.is_temporary() && attempt < ATTEMPTS => {
                sleep(pause_after(attempt));
                attempt += 1;
            }
            answer => return answer,
        }
    }
}

fn pause_after(attempt: u32) -> Duration {
    Duration::from_secs(1) * attempt
}

/// Maintenance at one key.
struct Work {
    server: Server,
    key: String,
    body: Map<String, Value>,
}

impl Work {
    fn known(connection: &Connection, key: String) -> Result<Self, Failure> {
        Ok(Self {
            server: Server::connect(connection)?,
            key,
            body: Map::new(),
        })
    }

    fn new(connection: &Connection, key: String, covers: &Covers, described: &Described) -> Result<Self, Failure> {
        let mut work = Self::known(connection, key)?;
        let selector: Map<String, Value> = [
            ("tags", &covers.tags),
            ("groups", &covers.groups),
            ("environments", &covers.environments),
            ("services", &covers.services),
        ]
        .into_iter()
        .filter(|(_, names)| !names.is_empty())
        .map(|(field, names)| (field.to_owned(), json!(names)))
        .collect();

        work.body.insert("title".into(), json!(described.title));
        if let Some(description) = &described.description {
            work.body.insert("description".into(), json!(description));
        }
        if !selector.is_empty() {
            work.body.insert("selector".into(), selector.into());
        }
        if !covers.monitors.is_empty() {
            work.body.insert("monitor_keys".into(), json!(covers.monitors));
        }

        Ok(work)
    }

    fn start(&self, minutes: u32, timeout: Duration) -> Result<Value, Fault> {
        let mut body = self.body.clone();
        body.insert("duration_minutes".into(), json!(minutes));

        self.server.send(Method::Put, &self.path(""), &body.into(), timeout)
    }

    /// Why it did not start. Only a server from before this answers that it does not exist.
    fn explain(&self, fault: Fault) -> Failure {
        match fault.status() {
            Some(404) => too_old(&self.server, "maintenance"),
            _ => fault.into(),
        }
    }

    fn renew(&self, minutes: u32, timeout: Duration) -> Result<Value, Fault> {
        let body = json!({"minutes": minutes});

        self.server.send(Method::Post, &self.path("/renewal"), &body, timeout)
    }

    fn finish(&self, timeout: Duration) -> Result<Value, Fault> {
        self.server
            .send(Method::Post, &self.path("/completion"), &json!({}), timeout)
    }

    fn path(&self, action: &str) -> String {
        format!("/v1/maintenance-windows/by-key/{}{action}", segment(&self.key))
    }
}
