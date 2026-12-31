//! `uppy plan` and `uppy apply`. The server compares; this only sends the files and shows the answer.

use std::collections::BTreeSet;
use std::thread::sleep;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::api::{Fault, Method, Server};
use crate::args::{Adopt, ApplyArgs, Choices, Connection, Files, Output, PlanArgs, Prune, testing};
use crate::console;
use crate::document::{Document, Problem};
use crate::failure::{CHANGES, CONFLICT, ERROR, FINE, Failure, Outcome};
use crate::plan;
use crate::secrets::{self, Missing};
use crate::version;

/// A little longer than the server gives itself.
const TIMEOUT: Duration = Duration::from_secs(150);
const LOST_ANSWERS: u32 = 3;

pub fn plan(args: &PlanArgs, connection: &Connection) -> Outcome {
    let request = Request::read(&args.files, &args.choices, Missing::Unknown)?;
    let server = Server::connect(connection)?;
    let answer = request.preview(&server, args.output)?;

    match args.output {
        Output::Json => console::print_json(&answer),
        Output::Text => {
            plan::show(&answer);
            if let Some(fingerprint) = answer["fingerprint"].as_str().filter(|_| answer["changed"] == true) {
                console::note(&format!(
                    "To carry out exactly this plan, run `uppy apply` with the same options and --expect {fingerprint}"
                ));
            }
        }
    }
    plan::warnings(&answer);
    request.warn_of_missing_lists(&answer);

    Ok(match answer["changed"] == true && args.detailed_exitcode {
        true => CHANGES,
        false => FINE,
    })
}

pub fn apply(args: &ApplyArgs, connection: &Connection) -> Outcome {
    let reads_input = args.files.files.iter().any(|file| file.as_os_str() == "-");

    if !args.yes && (reads_input || !console::is_interactive()) {
        return Err("there is no terminal to ask on. Look at `uppy plan` first, then use `uppy apply --yes`".into());
    }

    let mut request = Request::read(&args.files, &args.choices, Missing::Refuse)?;
    let server = Server::connect(connection)?;
    let planned = request.preview(&server, args.output)?;
    let fingerprint = planned["fingerprint"].as_str().unwrap_or_default();

    // With a key that cannot compare secrets, applying is what tells that the key cannot apply either.
    let is_done = planned["changed"] != true && !has_uncompared_secrets(&planned);
    if is_done {
        report(&planned, args.output);
        request.warn_of_missing_lists(&planned);
        return Ok(FINE);
    }

    if args.output == Output::Text {
        plan::show(&planned);
        plan::warnings(&planned);
        request.warn_of_missing_lists(&planned);
    }
    if args.expect.as_deref().is_some_and(|expected| expected != fingerprint) {
        return Err(Failure::new(
            CONFLICT,
            format!("the plan is no longer the one you expect. Its fingerprint is now {fingerprint}"),
        ));
    }
    if !args.yes {
        if args.output == Output::Json {
            console::note(&plan::summary(&planned));
        }
        confirm(&planned)?;
    }

    request.expect(fingerprint);
    let answer = request.carry_out(&server, args.output)?;
    match args.output {
        Output::Json => console::print_json(&answer),
        Output::Text => console::print(&plan::summary(&answer)),
    }

    Ok(FINE)
}

fn report(answer: &Value, output: Output) {
    match output {
        Output::Json => console::print_json(answer),
        Output::Text => plan::show(answer),
    }
    plan::warnings(answer);
}

fn has_uncompared_secrets(answer: &Value) -> bool {
    let items = answer["items"].as_array().map(Vec::as_slice).unwrap_or_default();

    items.iter().any(|item| {
        item["secrets_not_compared"]
            .as_array()
            .is_some_and(|fields| !fields.is_empty())
    })
}

fn confirm(planned: &Value) -> Result<(), Failure> {
    let deletions = plan::deletions(planned);
    let is_sure = match deletions {
        0 => matches!(
            console::ask("Carry this out? [y/N]").to_lowercase().as_str(),
            "y" | "yes"
        ),
        _ => {
            let question = format!("This deletes {deletions} for good. Type {deletions} to carry it out:");
            console::ask(&question) == deletions.to_string()
        }
    };

    if is_sure {
        Ok(())
    } else {
        Err("stopped, nothing was changed".into())
    }
}

struct Request {
    document: Document,
    body: Value,
}

impl Request {
    fn read(files: &Files, choices: &Choices, missing: Missing) -> Result<Self, Failure> {
        let mut document = Document::read(&files.files)?;
        let filled = secrets::fill(&mut document, missing);
        document.refuse(&filled.problems)?;
        for warning in &filled.warnings {
            console::warn(document.describe(warning).trim_start());
        }

        let mut body = document.to_json();
        let mut options = document.options();
        let mut choose = |name: &str, value: Option<Value>| {
            if let Some(value) = value {
                options.insert(name.into(), value);
            }
        };
        choose(
            "prune",
            choices.prune.map(|prune| match prune {
                Prune::None => json!("none"),
                Prune::Pause => json!("pause"),
                Prune::Delete => json!("delete"),
            }),
        );
        choose("max_prunes", choices.max_prunes.map(Value::from));
        choose(
            "allow_empty",
            (!choices.allow_empty.is_empty()).then(|| json!(choices.allow_empty)),
        );
        choose(
            "adopt",
            choices.adopt.map(|adopt| match adopt {
                Adopt::None => json!("none"),
                Adopt::Unmanaged => json!("unmanaged"),
                Adopt::Any => json!("any"),
            }),
        );
        body.insert("options".into(), options.into());

        Ok(Self {
            document,
            body: body.into(),
        })
    }

    /// Pruning passes over a kind without a list, which is hard to tell from a prune that did not work.
    fn warn_of_missing_lists(&self, answer: &Value) {
        let prune = self.body["options"]["prune"].as_str().unwrap_or("none");
        let lists: BTreeSet<String> = answer["items"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|item| item["action"] == "orphaned")
            // Pausing is nothing a service can do, with a list or without...
            .filter(|item| prune == "delete" || prune == "pause" && item["kind"] != "service")
            .filter_map(|item| Some(format!("{}s", item["kind"].as_str()?)))
            .filter(|list| self.body.get(list).is_none())
            .collect();

        for list in lists {
            console::warn(&format!(
                "the files have no `{list}`, so nothing of it is pruned. If that is meant, write `{list}: []` and use --allow-empty {list}"
            ));
        }
    }

    fn expect(&mut self, fingerprint: &str) {
        self.body["options"]["expect"] = json!(fingerprint);
    }

    fn preview(&self, server: &Server, output: Output) -> Result<Value, Failure> {
        server
            .send(Method::Post, "/v1/apply/preview", &self.body, TIMEOUT)
            .map_err(|fault| self.explain(server, &fault, output))
    }

    /// Sends the plan until there is an answer. That is safe: the server refuses a plan that no longer fits, and one that
    /// was carried out already leaves nothing to do.
    fn carry_out(&self, server: &Server, output: Output) -> Result<Value, Failure> {
        let give_up = Instant::now() + testing("UPPY_TEST_PATIENCE_MS").unwrap_or(Duration::from_secs(300));
        let mut lost = 0;
        let mut has_said_so = false;

        loop {
            let fault = match server.send(Method::Post, "/v1/apply", &self.body, TIMEOUT) {
                Ok(answer) => {
                    if lost > 0 && answer["changed"] == false {
                        console::note("An earlier attempt had already carried it out.");
                    }
                    return Ok(answer);
                }
                Err(fault) => fault,
            };

            let pause = match &fault {
                Fault::Refused { retry_after, .. } if fault.code() == Some("apply_in_progress") => {
                    if !has_said_so {
                        console::note("Another run is being applied; waiting for it to finish.");
                        has_said_so = true;
                    }
                    retry_after
                        .unwrap_or(Duration::from_secs(2))
                        .min(Duration::from_secs(30))
                }
                fault if fault.lost_the_answer() && lost < LOST_ANSWERS => {
                    lost += 1;
                    console::note(&format!("{fault}. Trying again, which is safe."));
                    Duration::from_secs(1) * lost
                }
                _ => return Err(self.explain(server, &fault, output)),
            };

            if Instant::now() + pause >= give_up {
                return Err(self.explain(server, &fault, output));
            }
            sleep(pause);
        }
    }

    fn explain(&self, server: &Server, fault: &Fault, output: Output) -> Failure {
        if fault.status() == Some(404) {
            return too_old(server, "apply");
        }
        let Fault::Refused { status, body, .. } = fault else {
            return Failure::new(fault.exit_code(), fault.to_string());
        };
        if output == Output::Json {
            console::print_json(body);
        }

        let mut message = match body["errors"].as_array() {
            Some(_) => format!("{} (status {status})", body["message"].as_str().unwrap_or("refused")),
            None => fault.to_string(),
        };
        for error in body["errors"].as_array().into_iter().flatten() {
            message += &format!("\n{}", self.describe(error));
        }
        if let Some(hint) = body["hint"].as_str() {
            message += &format!("\n{hint}");
        }
        if let Some(advice) = fault.code().and_then(advice) {
            message += &format!("\n{advice}");
        }

        Failure::new(fault.exit_code(), message)
    }

    fn describe(&self, error: &Value) -> String {
        let text = |field: &str| error[field].as_str().unwrap_or_default();
        let (place, name) = match text("path") {
            "" => (None, format!("{} {}", text("kind"), text("key")).trim().to_owned()),
            path => self.document.locate(path),
        };
        let message = match name.as_str() {
            "" => text("message").to_owned(),
            name => format!("{name}: {}", text("message")),
        };

        self.document.describe(&Problem { place, message })
    }
}

fn advice(code: &str) -> Option<&'static str> {
    Some(match code {
        "owned_by_other" => {
            "To take over what nothing manages yet, use --adopt. --adopt=any also takes from another tool or scope."
        }
        "too_many_prunes" => "If this is right, allow more with --max-prunes.",
        "empty_kind" => "If this is right, allow it with --allow-empty and the kind.",
        "plan_changed" => "Something changed since the plan was made. Look at `uppy plan` again.",
        _ => return None,
    })
}

/// For a path the server does not have.
pub fn too_old(server: &Server, what: &str) -> Failure {
    let message = match version::of(server) {
        Ok(version) => format!(
            "{} runs uppybase {version}, which does not have `{what}` yet. Upgrade the server first",
            server.base()
        ),
        Err(fault) => format!("there is no uppybase at {}: {fault}", server.base()),
    };

    Failure::new(ERROR, message)
}
