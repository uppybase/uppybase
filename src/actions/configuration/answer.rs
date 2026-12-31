//! What a client that sends a document gets back.

use laravel::prelude::*;
use serde::Serialize;
use serde_json::{Value, json};

use super::document::{MOST_ITEMS, Unreadable, VERSION};
use super::fields::Problem;
use super::fields::{UNKNOWN_FIELD, UNKNOWN_VALUE};
use super::plan::{Entry, Plan, Summary, Warning};

#[derive(Debug, Serialize)]
pub struct Answer {
    version: i64,
    applied: bool,
    pub changed: bool,
    pub fingerprint: String,
    pub summary: Summary,
    items: Vec<Entry>,
    warnings: Vec<Warning>,
}

impl Answer {
    pub fn new(plan: Plan, fingerprint: String, applied: bool) -> Self {
        Self {
            version: VERSION,
            applied,
            changed: plan.has_work(),
            fingerprint,
            summary: plan.summary(),
            items: plan.entries,
            warnings: plan.warnings,
        }
    }
}

/// Why nothing was done. The codes are part of what clients rely on.
#[derive(Debug, thiserror::Error)]
#[error("{message}")]
pub struct Refusal {
    status: StatusCode,
    code: &'static str,
    message: String,
    errors: Vec<Problem>,
    fingerprint: Option<String>,
}

impl Refusal {
    fn new(status: StatusCode, code: &'static str, message: impl Into<String>) -> Self {
        Self {
            status,
            code,
            message: message.into(),
            errors: Vec::new(),
            fingerprint: None,
        }
    }

    pub fn conflict(code: &'static str, message: impl Into<String>) -> Self {
        Self::new(StatusCode::CONFLICT, code, message)
    }

    pub fn not_json() -> Self {
        let message = "The body must be a document in JSON.";

        Self::new(StatusCode::UNPROCESSABLE_ENTITY, "invalid_document", message)
    }

    /// The same for a request that the framework refuses before a handler sees it.
    pub fn of_status(status: StatusCode) -> Option<Self> {
        match status {
            StatusCode::BAD_REQUEST => Some(Self::new(
                status,
                "invalid_document",
                "The body must be a document in JSON.",
            )),
            StatusCode::PAYLOAD_TOO_LARGE => Some(Self::new(
                status,
                "too_large",
                "The document is larger than 10 megabytes.",
            )),
            _ => None,
        }
    }

    pub fn unreadable(why: &Unreadable, problems: Vec<Problem>) -> Self {
        let refuse = |code, message| Self::new(StatusCode::UNPROCESSABLE_ENTITY, code, message);

        match why {
            Unreadable::Version => refuse(
                "unsupported_version",
                format!(
                    "uppybase {} only knows version {VERSION} of the document.",
                    env!("CARGO_PKG_VERSION")
                ),
            ),
            Unreadable::TooLarge(count) => refuse(
                "too_large",
                format!("The document has {count} items, and may have {MOST_ITEMS} at most."),
            ),
            Unreadable::Invalid => Self::invalid(problems),
        }
    }

    /// The document cannot be applied to any installation, or refers to what this one does not have.
    pub fn invalid(problems: Vec<Problem>) -> Self {
        let is_about_secrets = problems.iter().all(|problem| problem.code == Some("secret_unknown"));
        let code = if is_about_secrets {
            "secret_unknown"
        } else {
            "invalid_document"
        };

        Self::of(StatusCode::UNPROCESSABLE_ENTITY, code, problems)
    }

    /// Something stored is in the way. The first conflict gives the answer its code; each has its own.
    pub fn in_the_way(conflicts: Vec<Problem>) -> Self {
        let code = conflicts.first().and_then(|conflict| conflict.code);

        Self::of(StatusCode::CONFLICT, code.unwrap_or("conflict"), conflicts)
    }

    fn of(status: StatusCode, code: &'static str, errors: Vec<Problem>) -> Self {
        let message = match errors.as_slice() {
            [] => "Nothing was changed.".to_owned(),
            [only] => only.message.clone(),
            [first, rest @ ..] => format!("{} (and {} more)", first.message, rest.len()),
        };

        Self {
            errors,
            ..Self::new(status, code, message)
        }
    }

    pub fn busy() -> Self {
        Self::conflict(
            "apply_in_progress",
            "This configuration is being applied by someone else. Try again in a moment.",
        )
    }

    pub fn plan_changed(fingerprint: String) -> Self {
        Self {
            fingerprint: Some(fingerprint),
            ..Self::conflict(
                "plan_changed",
                "Applying this now does something else than what was agreed to. Preview it again.",
            )
        }
    }

    pub fn response(&self) -> Response {
        let mut body = json!({ "message": self.message, "code": self.code });

        if !self.errors.is_empty() {
            body["errors"] = json!(self.errors);
        }
        if let Some(fingerprint) = &self.fingerprint {
            body["fingerprint"] = json!(fingerprint);
        }
        if self.code == "unsupported_version" {
            body["supported"] = Value::from(vec![VERSION]);
        }
        let is_unknown = |problem: &Problem| matches!(problem.code, Some(UNKNOWN_FIELD | UNKNOWN_VALUE));
        if self.errors.iter().any(is_unknown) {
            body["hint"] = json!(format!(
                "This is uppybase {}. What came with a newer version is unknown to it until it is upgraded.",
                env!("CARGO_PKG_VERSION")
            ));
        }

        let answer = Json(body).with_status(self.status);

        match self.code {
            "apply_in_progress" => answer.with_headers([("Retry-After", "5")]).into_response(),
            _ => answer.into_response(),
        }
    }
}
