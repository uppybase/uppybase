//! Reads JSON strictly and finds everything that is wrong with it at once. A type says of a number that it is one and
//! nothing else will do, an unknown field is a mistake, and every problem names its place. No message repeats what was
//! sent, as that may be a secret.

use std::cell::{Cell, RefCell};
use std::ops::RangeInclusive;

use laravel::str::Uuid;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};
use url::Url;

/// Something that keeps a configuration from being applied, and where it is.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Problem {
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<&'static str>,
    pub message: String,
}

#[derive(Default)]
pub struct Problems {
    found: RefCell<Vec<Problem>>,
    times: Cell<usize>,
}

impl Problems {
    /// A field that comes from the defaults is read for every item, and is one mistake all the same: also when what is
    /// allowed differs between those items.
    pub fn add(&self, problem: Problem) {
        let mut found = self.found.borrow_mut();
        self.times.set(self.times.get() + 1);

        let is_known = |known: &Problem| known.key.is_none() && known.path == problem.path;

        if problem.key.is_some() || !found.iter().any(is_known) {
            found.push(problem);
        }
    }

    /// What `read` makes of something, or `None` when anything is wrong with it.
    pub fn none_in<T>(&self, read: impl FnOnce() -> Option<T>) -> Option<T> {
        let before = self.times.get();
        let found = read();

        found.filter(|_| self.times.get() == before)
    }

    pub fn is_empty(&self) -> bool {
        self.times.get() == 0
    }

    pub fn into_inner(self) -> Vec<Problem> {
        self.found.into_inner()
    }
}

pub const UNKNOWN_FIELD: &str = "unknown_field";
pub const UNKNOWN_VALUE: &str = "unknown_value";

/// The item a problem is about.
#[derive(Clone, Copy)]
pub struct Item<'a> {
    pub kind: &'static str,
    pub key: Option<&'a str>,
}

/// A value and where it is.
#[derive(Clone)]
pub struct Place<'a> {
    pub path: String,
    pub value: &'a Value,
    item: Option<Item<'a>>,
    problems: &'a Problems,
}

impl<'a> Place<'a> {
    pub fn new(path: impl Into<String>, value: &'a Value, problems: &'a Problems) -> Self {
        Self {
            path: path.into(),
            value,
            item: None,
            problems,
        }
    }

    pub fn of(mut self, item: Item<'a>) -> Self {
        self.item = Some(item);
        self
    }

    /// Notes what is wrong with the value. It is `None` for whoever reads on to find the rest.
    pub fn refuse<T>(&self, message: impl Into<String>) -> Option<T> {
        report(self.problems, &self.path, self.item, None, message);

        None
    }

    /// The same for a value that a newer version may know.
    pub fn refuse_unknown<T>(&self, message: impl Into<String>) -> Option<T> {
        report(self.problems, &self.path, self.item, Some(UNKNOWN_VALUE), message);

        None
    }

    /// The same for a value of the wrong type, such as a number that was sent as text.
    pub fn refuse_type<T>(&self, message: impl Into<String>) -> Option<T> {
        report(self.problems, &self.path, self.item, Some("wrong_type"), message);

        None
    }

    pub fn text(&self, most: usize) -> Option<String> {
        let Value::String(text) = self.value else {
            return self.refuse_type("Must be text.");
        };

        if text.chars().count() > most {
            return self.refuse(format!("May not be longer than {most} characters."));
        }

        // Postgres cannot store it...
        if text.contains('\0') {
            return self.refuse("May not hold a null character.");
        }

        Some(text.clone())
    }

    /// Text with something in it.
    pub fn filled(&self, most: usize) -> Option<String> {
        let text = self.text(most)?;

        match text.trim().is_empty() {
            true => self.refuse("May not be empty."),
            false => Some(text),
        }
    }

    /// Text that only holds certain characters.
    pub fn text_of(&self, most: usize, is_allowed: impl Fn(char) -> bool, message: &str) -> Option<String> {
        let text = self.filled(most)?;

        match text.chars().all(is_allowed) {
            true => Some(text),
            false => self.refuse(message),
        }
    }

    pub fn url(&self, schemes: &[&str]) -> Option<String> {
        let url = self.filled(2048)?;
        let is_clean = !url
            .chars()
            .any(|char| char.is_control() || char.is_whitespace() || char == '\\');
        let parsed = Url::parse(&url).ok().filter(|_| is_clean && url.contains("://"));

        match parsed.is_some_and(|parsed| schemes.contains(&parsed.scheme()) && parsed.has_host()) {
            true => Some(url),
            false => self.refuse(format!("Must be an {} URL.", schemes.join(" or "))),
        }
    }

    /// A name people read, without the spaces around it.
    pub fn name(&self, most: usize) -> Option<String> {
        self.filled(most).map(|name| name.trim().to_owned())
    }

    pub fn integer<T: TryFrom<i64>>(&self, range: RangeInclusive<i64>) -> Option<T> {
        let number = self.value.as_i64().filter(|number| range.contains(number));
        let message = || format!("Must be a whole number between {} and {}.", range.start(), range.end());

        match number.and_then(|number| T::try_from(number).ok()) {
            Some(number) => Some(number),
            None if !self.value.is_number() => self.refuse_type(message()),
            None => self.refuse(message()),
        }
    }

    pub fn boolean(&self) -> Option<bool> {
        self.value
            .as_bool()
            .or_else(|| self.refuse_type("Must be true or false."))
    }

    pub fn id(&self) -> Option<Uuid> {
        let id = self.word("Must be the id of a record.")?.parse().ok();

        id.or_else(|| self.refuse("Must be the id of a record."))
    }

    /// One of a few words.
    pub fn choice<T: DeserializeOwned>(&self, among: &[&str]) -> Option<T> {
        let message = format!("Must be one of {}.", among.join(", "));
        let is_known = among.contains(&self.word(&message)?);
        let choice = is_known.then(|| T::deserialize(self.value).ok()).flatten();

        choice.or_else(|| self.refuse_unknown(message))
    }

    /// Text that means something only when it is one of a few things, which `message` tells.
    pub fn word(&self, message: &str) -> Option<&'a str> {
        self.value.as_str().or_else(|| self.refuse_type(message))
    }

    /// The field that says which other fields an object may have.
    pub fn variant<T: DeserializeOwned>(&self, name: &str, among: &[&str]) -> Option<T> {
        let Value::Object(fields) = self.value else {
            return self.refuse_type("Must be an object.");
        };
        let place = Place {
            path: format!("{}.{name}", self.path),
            ..self.clone()
        };

        match fields.get(name).filter(|value| !value.is_null()) {
            Some(value) => Place { value, ..place }.choice(among),
            None => place.refuse("This field is required."),
        }
    }

    pub fn list(&self, most: usize) -> Option<Vec<Place<'a>>> {
        let Value::Array(values) = self.value else {
            return self.refuse_type("Must be a list.");
        };

        if values.len() > most {
            return self.refuse(format!("May not have more than {most} items."));
        }

        let place = |(index, value)| Place {
            path: format!("{}[{index}]", self.path),
            value,
            ..self.clone()
        };

        Some(values.iter().enumerate().map(place).collect())
    }

    /// The fields of an object, which may have only these.
    pub fn object(&self, allowed: &'static [&'static str]) -> Option<Fields<'a>> {
        let Value::Object(own) = self.value else {
            return self.refuse_type("Must be an object.");
        };
        let fields = Fields {
            path: self.path.clone(),
            own,
            defaults: None,
            item: self.item,
            problems: self.problems,
        };

        for name in own.keys().filter(|name| !allowed.contains(&name.as_str())) {
            let path = fields.path_of(name);
            report(self.problems, &path, self.item, Some(UNKNOWN_FIELD), "Unknown field.");
        }

        Some(fields)
    }
}

/// The fields of an object, some of which may come from defaults.
#[derive(Clone)]
pub struct Fields<'a> {
    path: String,
    own: &'a Map<String, Value>,
    defaults: Option<(&'a str, &'a Map<String, Value>)>,
    item: Option<Item<'a>>,
    problems: &'a Problems,
}

impl<'a> Fields<'a> {
    /// Fills the fields these leave out from `defaults`, which are found at `path`. A `null` is not left out.
    pub fn or(mut self, path: &'a str, defaults: &'a Map<String, Value>) -> Self {
        self.defaults = Some((path, defaults));
        self
    }

    pub fn get(&self, name: &str) -> Option<Place<'a>> {
        if let Some(value) = self.own.get(name) {
            return Some(Place {
                path: self.path_of(name),
                value,
                item: self.item,
                problems: self.problems,
            });
        }

        let (path, defaults) = self.defaults?;
        let value = defaults.get(name)?;

        Some(Place::new(format!("{path}.{name}"), value, self.problems))
    }

    pub fn has(&self, name: &str) -> bool {
        self.get(name).is_some()
    }

    /// Whether the object itself names the field, whatever the defaults say.
    pub fn names(&self, name: &str) -> bool {
        self.own.get(name).is_some_and(|value| !value.is_null())
    }

    fn path_of(&self, name: &str) -> String {
        match self.path.is_empty() {
            true => name.to_owned(),
            false => format!("{}.{name}", self.path),
        }
    }

    pub fn refuse<T>(&self, name: &str, message: impl Into<String>) -> Option<T> {
        report(self.problems, &self.path_of(name), self.item, None, message);

        None
    }

    pub fn required<T>(&self, name: &str, read: impl FnOnce(&Place<'a>) -> Option<T>) -> Option<T> {
        match self.get(name) {
            Some(place) if !place.value.is_null() => read(&place),
            _ => self.refuse(name, "This field is required."),
        }
    }

    /// A field that may be left out but cannot be cleared.
    pub fn optional<T>(&self, name: &str, read: impl FnOnce(&Place<'a>) -> Option<T>) -> Option<T> {
        let place = self.get(name)?;

        match place.value.is_null() {
            true => place.refuse("Cannot be null. Leave it out for the default."),
            false => read(&place),
        }
    }

    /// A field that `null` clears, which reads the same as leaving it out.
    pub fn nullable<T>(&self, name: &str, read: impl FnOnce(&Place<'a>) -> Option<T>) -> Option<T> {
        self.get(name)
            .filter(|place| !place.value.is_null())
            .and_then(|place| read(&place))
    }
}

fn report(
    problems: &Problems,
    path: &str,
    item: Option<Item<'_>>,
    code: Option<&'static str>,
    message: impl Into<String>,
) {
    problems.add(Problem {
        path: path.to_owned(),
        kind: item.map(|item| item.kind),
        key: item.and_then(|item| item.key).map(str::to_owned),
        code,
        message: message.into(),
    });
}
