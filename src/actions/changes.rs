//! What sets something stored apart from what someone wants it to be, as an answer and the log tell it.

use serde::Serialize;
use serde_json::{Value, json};

/// A field that differs. Of a secret it says no more than that.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Change {
    pub field: String,
    #[serde(flatten)]
    pub what: Difference,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(untagged)]
pub enum Difference {
    Shown { from: Value, to: Value },
    Secret { secret: bool },
}

impl Change {
    pub fn new(field: impl Into<String>, from: impl Serialize, to: impl Serialize) -> Self {
        Self {
            field: field.into(),
            what: Difference::Shown {
                from: json!(from),
                to: json!(to),
            },
        }
    }

    pub fn secret(field: impl Into<String>) -> Self {
        Self {
            field: field.into(),
            what: Difference::Secret { secret: true },
        }
    }

    pub fn is_secret(&self) -> bool {
        matches!(self.what, Difference::Secret { .. })
    }
}

/// The names of the fields for the log: a probe by its parts, and one of another type by that alone.
pub fn logged(changes: &[Change]) -> Vec<String> {
    let has_other_type = changes.iter().any(|change| change.field == "probe.type");
    let mut names: Vec<String> = Vec::new();

    for change in changes {
        let name = match change.field.strip_prefix("probe.") {
            Some(part) if has_other_type && part != "type" => continue,
            Some(part) => part.split(['.', '[']).next().unwrap_or(part),
            None => &change.field,
        };

        if !names.iter().any(|known| known == name) {
            names.push(name.to_owned());
        }
    }

    names
}
