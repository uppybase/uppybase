//! What the items of every kind have in common.

use laravel::str::Uuid;
use serde_json::Value;

use super::document::Kind;
use super::fields::{Fields, Place, Problem};
use crate::actions::identity;

/// One record as a document describes it.
pub trait Item: Sized {
    const KIND: Kind;

    /// What sets one record apart from the others, so it makes no sense for all of them.
    const WITHOUT_DEFAULT: &'static [&'static str];

    const FIELDS: &'static [&'static str];

    fn read(place: &Place<'_>, fields: &Fields<'_>) -> Option<Self>;

    /// Checks the defaults by themselves, so a mistake in one shows up even when every item names the field.
    fn check_defaults(fields: &Fields<'_>);

    fn head(&self) -> &Head;
}

/// Which record an item is about.
#[derive(Clone, Debug)]
pub struct Head {
    pub kind: Kind,
    pub path: String,
    pub key: String,
    pub adopt_id: Option<Uuid>,
    pub name: String,
}

impl Head {
    /// Reads the fields that say so. People read the record by what is in the field `name`.
    pub fn read(kind: Kind, place: &Place<'_>, fields: &Fields<'_>, name: &str, most: usize) -> Option<Self> {
        let key = fields.required("key", key);
        let adopt_id = fields.optional("adopt_id", Place::id);
        let name = fields.required(name, |place| place.name(most));

        Some(Self {
            kind,
            path: place.path.clone(),
            key: key?,
            adopt_id,
            name: name?,
        })
    }

    pub fn problem(&self, field: &str, code: Option<&'static str>, message: impl Into<String>) -> Problem {
        self.problem_at(&format!("{}.{field}", self.path), code, message)
    }

    /// The same for something deeper in the item.
    pub fn problem_at(&self, path: &str, code: Option<&'static str>, message: impl Into<String>) -> Problem {
        // One in the defaults is wrong once, not for every item...
        let is_own = path.starts_with(&self.path);

        Problem {
            path: path.to_owned(),
            kind: is_own.then_some(self.kind.name()),
            key: is_own.then(|| self.key.clone()),
            code,
            message: message.into(),
        }
    }
}

/// The key of something else, and where the document says it.
#[derive(Clone, Debug)]
pub struct Reference {
    pub path: String,
    pub key: String,
}

impl Reference {
    pub fn read(place: &Place<'_>) -> Option<Self> {
        Some(Self {
            path: place.path.clone(),
            key: key(place)?,
        })
    }

    pub fn list(place: &Place<'_>, most: usize) -> Option<Vec<Self>> {
        Some(place.list(most)?.iter().filter_map(Self::read).collect())
    }
}

pub fn key(place: &Place<'_>) -> Option<String> {
    let key = place.word(identity::PROBLEM)?;

    match identity::is_key(key) {
        true => Some(key.to_owned()),
        false => place.refuse(identity::PROBLEM),
    }
}

/// What a document says about a secret.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sent {
    /// The stored one stays.
    Nothing,
    Value,
    /// There should be none.
    Null,
    /// There is one, but whoever sent this does not know it.
    Unknown,
}

/// Why a secret of an item cannot be used.
pub struct SecretProblem {
    pub field: String,
    pub code: Option<&'static str>,
    pub message: String,
}

impl SecretProblem {
    pub fn unknown(field: impl Into<String>) -> Self {
        Self {
            field: field.into(),
            code: Some("secret_unknown"),
            message: "This secret is not known, so it cannot be stored. Send its value, or leave it out to keep the stored one.".to_owned(),
        }
    }
}

/// What a caller may learn, and what it asks for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Purpose {
    /// A plan for a key that may only read. It says nothing that depends on a stored secret.
    PreviewBlind,
    Preview,
    Apply,
}

impl Purpose {
    /// Whether a secret that was sent is left out of what is compared, so that the answer has to say so.
    pub fn leaves_out(self, sent: Sent) -> bool {
        match self {
            Purpose::PreviewBlind => sent != Sent::Nothing,
            _ => sent == Sent::Unknown,
        }
    }
}

/// A secret, which `{"$secret": "unknown"}` says there is one of without saying it.
pub fn read_secret(fields: &Fields<'_>, name: &str, is_optional: bool, most: usize) -> (Option<String>, Sent) {
    let Some(place) = fields.get(name) else {
        return (None, Sent::Nothing);
    };

    match place.value {
        Value::Null if is_optional => (None, Sent::Null),
        Value::Null => {
            place.refuse::<()>("Cannot be null. Leave it out to keep the stored one.");

            (None, Sent::Nothing)
        }
        Value::Object(sent) => {
            let is_unknown = sent.len() == 1 && sent.get("$secret").and_then(Value::as_str) == Some("unknown");

            if !is_unknown {
                place.refuse_type::<()>("Must be text, or {\"$secret\": \"unknown\"} in a preview.");
            }

            (None, Sent::Unknown)
        }
        _ => (place.filled(most), Sent::Value),
    }
}

/// Text that is as good as absent when there is nothing in it.
pub fn optional_text(fields: &Fields<'_>, name: &str, most: usize) -> Option<String> {
    let text = fields.nullable(name, |place| place.text(most));

    text.filter(|text| !text.is_empty())
}

/// A blank name means none, as everywhere else.
pub fn label(fields: &Fields<'_>, name: &str, most: usize) -> Option<String> {
    let label = fields.nullable(name, |place| place.text(most))?;
    let label = label.trim();

    (!label.is_empty()).then(|| label.to_owned())
}
