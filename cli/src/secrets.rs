//! Fills in `${env:NAME}`, after the files are read, so a value can never change what a file means.

use crate::api::KEY;
use crate::console;
use crate::document::{Content, Document, Field, Node, Place, Problem};

/// The only fields a variable may go into. Elsewhere its value would show up in the plan, the log and the app.
const FIELDS: [&str; 11] = [
    "monitors[].probe.headers[].value",
    "monitors[].probe.auth.password",
    "monitors[].probe.auth.token",
    "notification_channels[].webhook_url",
    "notification_channels[].url",
    "notification_channels[].bot_token",
    "notification_channels[].access_token",
    "notification_channels[].routing_key",
    "notification_channels[].user_key",
    "notification_channels[].config_key",
    "notification_channels[].password",
];

const START: &str = "${env:";

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Missing {
    /// Say that the secret is unknown, so that a plan can be made without it.
    Unknown,
    Refuse,
    /// Only look at how the variables are used.
    Ignore,
}

pub struct Filled {
    pub problems: Vec<Problem>,
    pub warnings: Vec<Problem>,
}

pub fn fill(document: &mut Document, missing: Missing) -> Filled {
    let mut filler = Filler {
        missing,
        filled: Filled {
            problems: Vec::new(),
            warnings: Vec::new(),
        },
    };
    filler.visit(&mut document.root, "");

    filler.filled
}

/// Whether the server gets something else than what is written here.
pub fn has_variable(text: &str) -> bool {
    text.contains(START)
}

struct Filler {
    missing: Missing,
    filled: Filled,
}

impl Filler {
    fn visit(&mut self, node: &mut Node, path: &str) {
        match &mut node.content {
            Content::List(items) => {
                let path = format!("{path}[]");
                items.iter_mut().for_each(|item| self.visit(item, &path));
            }
            Content::Map(fields) => {
                for field in fields {
                    if has_variable(&field.name) {
                        self.refuse(field.place, "a variable cannot be the name of a field");
                    }
                    let path = match path {
                        "" => field.name.clone(),
                        path => format!("{path}.{}", field.name),
                    };
                    self.visit(&mut field.value, &path);
                }
            }
            Content::Text(text) if has_variable(text) => {
                if holds_secret(path) {
                    let text = std::mem::take(text);
                    node.content = self.replace(text, node.place, path);
                } else {
                    let message = format!("`{path}` holds no secret, so ${{env:...}} is not filled in there");
                    self.refuse(node.place, message);
                }
            }
            _ => {}
        }
    }

    fn replace(&mut self, text: String, place: Place, path: &str) -> Content {
        let mut result = String::new();
        let mut rest = text.as_str();
        let mut is_unknown = false;

        while let Some((before, after)) = rest.split_once(START) {
            result += before;
            let Some((name, after)) = after.split_once('}').filter(|(name, _)| is_name(name)) else {
                self.refuse(
                    place,
                    format!("`{path}` holds a variable that is not written as ${{env:NAME}}"),
                );
                return Content::Text(text);
            };
            rest = after;

            if name == KEY {
                self.refuse(place, format!("{KEY} is for uppy itself and cannot be used in a file"));
                continue;
            }
            // GitHub Actions gives a secret that is not there as an empty variable.
            match std::env::var(name).ok().filter(|value| !value.is_empty()) {
                Some(value) => {
                    console::hide(&value);
                    result += &value;
                }
                None => {
                    is_unknown = true;
                    self.miss(name, place, path);
                }
            }
        }
        result += rest;

        match self.missing {
            Missing::Ignore => Content::Text(text),
            Missing::Unknown if is_unknown => unknown(place),
            _ => Content::Text(result),
        }
    }

    fn miss(&mut self, name: &str, place: Place, path: &str) {
        match self.missing {
            Missing::Refuse => self.refuse(place, format!("{name} is not set or empty, and `{path}` needs it")),
            Missing::Unknown => self.filled.warnings.push(Problem::at(
                place,
                format!("{name} is not set or empty, so whether `{path}` changes is not known"),
            )),
            Missing::Ignore => {}
        }
    }

    fn refuse(&mut self, place: Place, message: impl Into<String>) {
        self.filled.problems.push(Problem::at(place, message));
    }
}

fn unknown(place: Place) -> Content {
    Content::Map(vec![Field {
        name: "$secret".into(),
        place,
        value: Node {
            place,
            content: Content::Text("unknown".into()),
        },
    }])
}

fn holds_secret(path: &str) -> bool {
    FIELDS.contains(&path)
        || path
            .strip_prefix("defaults.notification_channels.")
            .is_some_and(|field| FIELDS.contains(&format!("notification_channels[].{field}").as_str()))
}

fn is_name(name: &str) -> bool {
    !name.starts_with(|first: char| first.is_ascii_digit())
        && !name.is_empty()
        && name.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}
