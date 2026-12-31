//! The files as one document, in which every value still knows where it was written.

use std::collections::HashMap;
use std::fmt;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use serde::de::{Deserialize, Deserializer, Error as _, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Number, Value, json};
use serde_saphyr::Spanned;
use serde_saphyr::options::DuplicateKeyPolicy;

use crate::console;
use crate::failure::Failure;

/// What the server takes at most in one request.
const LARGEST_DOCUMENT: usize = 10 * 1024 * 1024;

/// The kinds of the document, in its order.
pub const KINDS: [&str; 5] = [
    "notification_channels",
    "monitors",
    "services",
    "status_pages",
    "maintenance_windows",
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Place {
    file: usize,
    line: u64,
}

#[derive(Clone, Debug)]
pub struct Node {
    pub place: Place,
    pub content: Content,
}

#[derive(Clone, Debug)]
pub enum Content {
    Null,
    Bool(bool),
    Number(Number),
    Text(String),
    List(Vec<Node>),
    Map(Vec<Field>),
}

#[derive(Clone, Debug)]
pub struct Field {
    pub name: String,
    pub place: Place,
    pub value: Node,
}

impl Node {
    pub fn field(&self, name: &str) -> Option<&Field> {
        self.fields().iter().find(|field| field.name == name)
    }

    pub fn get(&self, name: &str) -> Option<&Node> {
        self.field(name).map(|field| &field.value)
    }

    pub fn fields(&self) -> &[Field] {
        match &self.content {
            Content::Map(fields) => fields,
            _ => &[],
        }
    }

    pub fn items(&self) -> &[Node] {
        match &self.content {
            Content::List(items) => items,
            _ => &[],
        }
    }

    pub fn text(&self) -> Option<&str> {
        match &self.content {
            Content::Text(text) => Some(text),
            _ => None,
        }
    }

    pub fn to_json(&self) -> Value {
        match &self.content {
            Content::Null => Value::Null,
            Content::Bool(value) => Value::Bool(*value),
            Content::Number(number) => Value::Number(number.clone()),
            Content::Text(text) => Value::String(text.clone()),
            Content::List(items) => items.iter().map(Node::to_json).collect(),
            Content::Map(fields) => fields
                .iter()
                .map(|field| (field.name.clone(), field.value.to_json()))
                .collect(),
        }
    }

    fn set_file(&mut self, file: usize) {
        self.place.file = file;

        match &mut self.content {
            Content::List(items) => items.iter_mut().for_each(|item| item.set_file(file)),
            Content::Map(fields) => {
                for field in fields {
                    field.place.file = file;
                    field.value.set_file(file);
                }
            }
            _ => {}
        }
    }
}

impl<'de> Deserialize<'de> for Node {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let spanned = Spanned::<Content>::deserialize(deserializer)?;

        Ok(Self {
            place: Place {
                file: 0,
                line: spanned.defined.line(),
            },
            content: spanned.value,
        })
    }
}

impl<'de> Deserialize<'de> for Content {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(ContentVisitor)
    }
}

struct ContentVisitor;

impl<'de> Visitor<'de> for ContentVisitor {
    type Value = Content;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a value")
    }

    fn visit_unit<E>(self) -> Result<Content, E> {
        Ok(Content::Null)
    }

    fn visit_none<E>(self) -> Result<Content, E> {
        Ok(Content::Null)
    }

    fn visit_some<D: Deserializer<'de>>(self, deserializer: D) -> Result<Content, D::Error> {
        Content::deserialize(deserializer)
    }

    fn visit_bool<E>(self, value: bool) -> Result<Content, E> {
        Ok(Content::Bool(value))
    }

    fn visit_i64<E>(self, value: i64) -> Result<Content, E> {
        Ok(Content::Number(value.into()))
    }

    fn visit_u64<E>(self, value: u64) -> Result<Content, E> {
        Ok(Content::Number(value.into()))
    }

    fn visit_f64<E: serde::de::Error>(self, value: f64) -> Result<Content, E> {
        Number::from_f64(value)
            .map(Content::Number)
            .ok_or_else(|| E::custom("this number cannot be sent"))
    }

    fn visit_str<E>(self, value: &str) -> Result<Content, E> {
        Ok(Content::Text(value.to_owned()))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut items: A) -> Result<Content, A::Error> {
        let mut list = Vec::new();
        while let Some(item) = items.next_element()? {
            list.push(item);
        }

        Ok(Content::List(list))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut fields: A) -> Result<Content, A::Error> {
        let mut map: Vec<Field> = Vec::new();
        while let Some(name) = fields.next_key::<Spanned<String>>()? {
            if let Some(first) = map.iter().find(|field| field.name == name.value) {
                return Err(A::Error::custom(format!(
                    "{}: `{}` is here twice, also on line {}",
                    name.defined.line(),
                    name.value,
                    first.place.line
                )));
            }
            map.push(Field {
                name: name.value,
                place: Place {
                    file: 0,
                    line: name.defined.line(),
                },
                value: fields.next_value()?,
            });
        }

        Ok(Content::Map(map))
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Problem {
    pub place: Option<Place>,
    pub message: String,
}

impl Problem {
    pub fn at(place: Place, message: impl Into<String>) -> Self {
        Self {
            place: Some(place),
            message: message.into(),
        }
    }
}

#[derive(Debug)]
pub struct Document {
    files: Vec<String>,
    pub root: Node,
}

impl Document {
    pub fn read(paths: &[PathBuf]) -> Result<Self, Failure> {
        let mut texts = Vec::new();
        for path in paths {
            read_path(path, &mut texts)?;
        }

        Self::merge(texts)
    }

    fn merge(texts: Vec<(String, String)>) -> Result<Self, Failure> {
        let mut document = Self {
            files: texts.iter().map(|(name, _)| name.clone()).collect(),
            root: Node {
                place: Place::default(),
                content: Content::Null,
            },
        };
        let mut problems = Vec::new();
        let mut merged: Vec<Field> = Vec::new();

        for (file, (name, text)) in texts.iter().enumerate() {
            let mut node = parse(text).map_err(|problem| format!("{name}{problem}"))?;
            node.set_file(file);

            match node.content {
                Content::Map(fields) => {
                    for field in fields {
                        document.add(&mut merged, field, &mut problems);
                    }
                }
                Content::Null => {}
                _ => problems.push(Problem::at(node.place, "a file holds fields such as `monitors:`")),
            }
        }

        document.root.content = Content::Map(merged);
        problems.extend(document.duplicate_keys());
        problems.extend(document.missing_basics());
        document.refuse(&problems)?;

        Ok(document)
    }

    fn add(&self, merged: &mut Vec<Field>, field: Field, problems: &mut Vec<Problem>) {
        // Only tells an editor which schema to use.
        if field.name == "$schema" {
            return;
        }
        if KINDS.contains(&field.name.as_str()) && !matches!(field.value.content, Content::List(_)) {
            let message = format!(
                "`{}` has to be a list. Leave it out to leave this kind alone, or write [] for none at all",
                field.name
            );
            problems.push(Problem::at(field.place, message));
            return;
        }

        let Some(known) = merged.iter_mut().find(|known| known.name == field.name) else {
            merged.push(field);
            return;
        };

        match (&mut known.value.content, field.value.content) {
            (Content::List(items), Content::List(more)) => items.extend(more),
            (Content::Number(known), Content::Number(same)) if field.name == "version" && *known == same => {}
            _ => {
                let message = format!(
                    "`{}` can be in one file only, and is also in {}",
                    field.name,
                    self.show(known.place)
                );
                problems.push(Problem::at(field.place, message));
            }
        }
    }

    fn duplicate_keys(&self) -> Vec<Problem> {
        let mut problems = Vec::new();

        for kind in self.root.fields() {
            let mut seen: HashMap<&str, Place> = HashMap::new();

            for key in kind.value.items().iter().filter_map(|item| item.get("key")) {
                let Some(text) = key.text() else { continue };

                if let Some(first) = seen.get(text) {
                    let message = format!(
                        "the key \"{text}\" is used twice in `{}`, also in {}",
                        kind.name,
                        self.show(*first)
                    );
                    problems.push(Problem::at(key.place, message));
                } else {
                    seen.insert(text, key.place);
                }
            }
        }

        problems
    }

    fn missing_basics(&self) -> Vec<Problem> {
        let mut problems = Vec::new();
        let mut miss = |place, message: &str| {
            problems.push(Problem {
                place,
                message: message.into(),
            });
        };
        let expect = self.root.get("options").and_then(|options| options.field("expect"));

        if self.root.get("version").is_none() {
            miss(None, "`version` is missing: write `version: 1` in one of the files");
        }
        match (self.root.get("scope"), self.root.field("managed_by")) {
            (None, None) => miss(
                None,
                "`scope` is missing: name this configuration, such as `scope: production`, so that uppy finds back what it made",
            ),
            (Some(_), Some(managed_by)) => {
                miss(
                    Some(managed_by.place),
                    "`managed_by` and `scope` say the same: leave one out",
                );
            }
            (Some(scope), None) if scope.text().is_none_or(str::is_empty) => {
                miss(
                    Some(scope.place),
                    "`scope` has to be a name, such as `scope: production`",
                );
            }
            _ => {}
        }
        if let Some(expect) = expect {
            miss(
                Some(expect.place),
                "`expect` belongs to one run: give it with `uppy apply --expect`",
            );
        }

        problems
    }

    /// What the server gets, without `options`.
    pub fn to_json(&self) -> Map<String, Value> {
        let mut body = Map::new();

        for field in self.root.fields() {
            match field.name.as_str() {
                "options" => {}
                "scope" => {
                    let managed_by = json!({"tool": "uppy", "scope": field.value.to_json()});
                    body.insert("managed_by".into(), managed_by);
                }
                name => {
                    body.insert(name.into(), field.value.to_json());
                }
            }
        }

        body
    }

    pub fn options(&self) -> Map<String, Value> {
        match self.root.get("options").map(Node::to_json) {
            Some(Value::Object(options)) => options,
            _ => Map::new(),
        }
    }

    /// Stops when there is anything wrong, and says all of it at once.
    pub fn refuse(&self, problems: &[Problem]) -> Result<(), Failure> {
        if problems.is_empty() {
            return Ok(());
        }

        let lines: Vec<String> = problems.iter().map(|problem| self.describe(problem)).collect();
        Err(format!("the files are not right\n{}", lines.join("\n")).into())
    }

    pub fn describe(&self, problem: &Problem) -> String {
        match problem.place {
            Some(place) => format!("  {}: {}", self.show(place), problem.message),
            None => format!("  {}", problem.message),
        }
    }

    fn show(&self, place: Place) -> String {
        match self.files.get(place.file) {
            Some(name) if place.line > 0 => format!("{name}:{}", place.line),
            Some(name) => name.clone(),
            None => "the files".into(),
        }
    }

    /// Finds back what the server calls `monitors[3].probe.url`: where it is written, and what to call it for a person.
    pub fn locate(&self, path: &str) -> (Option<Place>, String) {
        let steps = steps(path);
        let steps = match steps.as_slice() {
            [Step::Name("managed_by"), Step::Name("scope")] if self.root.get("managed_by").is_none() => {
                vec![Step::Name("scope")]
            }
            _ => steps,
        };
        let (place, _) = self.follow(&steps);

        let [Step::Name(kind), Step::Index(index), rest @ ..] = steps.as_slice() else {
            return (place, path.to_owned());
        };
        let item = self.root.get(kind).and_then(|items| items.items().get(*index));
        let name = item
            .and_then(|item| item.get("key"))
            .and_then(Node::text)
            .map_or_else(|| format!("{kind}[{index}]"), |key| format!("{kind} \"{key}\""));

        // A field the item does not name itself comes from the defaults of its kind.
        let from_defaults = match rest {
            [Step::Name(field), ..] if item.is_some_and(|item| item.get(field).is_none()) => {
                let mut in_defaults = vec![Step::Name("defaults"), Step::Name(kind)];
                in_defaults.extend_from_slice(rest);
                let (place, found) = self.follow(&in_defaults);
                place.filter(|_| found > 2)
            }
            _ => None,
        };

        (from_defaults.or(place), format!("{name}{}", named(rest)))
    }

    /// The place of the last of these steps that is there, and how many are.
    fn follow(&self, steps: &[Step]) -> (Option<Place>, usize) {
        let mut node = &self.root;
        let mut place = None;

        for (depth, step) in steps.iter().enumerate() {
            let next = match step {
                Step::Name(name) => node.field(name).map(|field| (field.place, &field.value)),
                Step::Index(index) => node.items().get(*index).map(|item| (item.place, item)),
            };
            let Some((found, value)) = next else {
                return (place, depth);
            };
            place = Some(found);
            node = value;
        }

        (place, steps.len())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step<'a> {
    Name(&'a str),
    Index(usize),
}

fn steps(path: &str) -> Vec<Step<'_>> {
    path.split(['.', '['])
        .map(|part| part.trim_end_matches(']'))
        .filter(|part| !part.is_empty())
        .map(|part| part.parse().map_or(Step::Name(part), Step::Index))
        .collect()
}

fn named(steps: &[Step]) -> String {
    let mut text = String::new();

    for step in steps {
        match step {
            Step::Name(name) if text.is_empty() => text = format!(", {name}"),
            Step::Name(name) => text += &format!(".{name}"),
            Step::Index(index) => text += &format!("[{index}]"),
        }
    }

    text
}

/// JSON is YAML too, so one parser reads both and knows the lines of both.
fn parse(text: &str) -> Result<Node, String> {
    parse_with(text, DuplicateKeyPolicy::Error).map_err(|(is_duplicate, message)| {
        // The parser only knows where the second one is. `Content` also remembers the first.
        match parse_with(text, DuplicateKeyPolicy::PassThrough) {
            Err((_, better)) if is_duplicate => better
                .split_once(": ")
                .map_or(message, |(_, with_its_own_line)| format!(":{with_its_own_line}")),
            _ => message,
        }
    })
}

/// Fails with what is wrong, and whether that is a name that is used twice.
fn parse_with(text: &str, duplicate_keys: DuplicateKeyPolicy) -> Result<Node, (bool, String)> {
    // Aliases are for sharing a few fields between items, not for growing a small file into a large one.
    let options = serde_saphyr::options! {
        budget: serde_saphyr::budget! {
            max_reader_input_bytes: Some(LARGEST_DOCUMENT),
            max_documents: 1,
            max_depth: 32,
            max_nodes: 1_000_000,
            max_events: 2_000_000,
            max_total_scalar_bytes: LARGEST_DOCUMENT,
            max_anchors: 1_000,
            max_aliases: 10_000,
            max_merge_keys: 10_000,
            enforce_alias_anchor_ratio: false,
        },
        alias_limits: serde_saphyr::alias_limits! {
            max_total_replayed_events: 200_000,
            max_replay_stack_depth: 8,
            max_alias_expansions_per_anchor: 5_000,
        },
        duplicate_keys: duplicate_keys,
        strict_booleans: true,
        // 0755 and 1_000 are read differently by other parsers, so the server gets them as text and says so.
        leading_zero_numbers_as_strings: true,
        allow_numeric_underscores: false,
        reject_unsupported_tags: true,
    };

    if text.len() > LARGEST_DOCUMENT {
        let message = " is larger than 10 MB, more than the server takes. Split it over more scopes";
        return Err((false, message.into()));
    }

    serde_saphyr::from_str_with_options::<Option<Node>>(text, options)
        .map(|node| {
            node.unwrap_or(Node {
                place: Place::default(),
                content: Content::Null,
            })
        })
        .map_err(|error| {
            let line = error.location().map_or(0, |location| location.line());
            // Without the lines around it, as those may hold a secret.
            let message = error.without_snippet().to_string();
            let message = message.split(" at line ").next().unwrap_or(&message);
            let is_duplicate = matches!(error.original_error(), serde_saphyr::Error::DuplicateMappingKey { .. });
            (is_duplicate, format!(":{line}: {message}"))
        })
}

fn read_path(path: &Path, texts: &mut Vec<(String, String)>) -> Result<(), Failure> {
    let name = path.display().to_string();
    let unreadable = |error: io::Error| Failure::from(format!("cannot read {name}: {error}"));

    if name == "-" {
        let mut text = String::new();
        io::stdin()
            .lock()
            .take(LARGEST_DOCUMENT as u64 + 1)
            .read_to_string(&mut text)
            .map_err(unreadable)?;
        texts.push(("standard input".into(), text));
        return Ok(());
    }
    if !path.is_dir() {
        texts.push((name.clone(), fs::read_to_string(path).map_err(unreadable)?));
        return Ok(());
    }

    let mut entries: Vec<PathBuf> = fs::read_dir(path)
        .and_then(|entries| entries.map(|entry| entry.map(|entry| entry.path())).collect())
        .map_err(unreadable)?;
    entries.retain(|entry| !is_hidden(entry));
    entries.sort();
    let (directories, mut files): (Vec<_>, Vec<_>) = entries.into_iter().partition(|entry| entry.is_dir());
    files.retain(|file| is_configuration(file));

    if !directories.is_empty() {
        let names: Vec<String> = directories.iter().map(|path| path.display().to_string()).collect();
        console::note(&format!(
            "Not read, as they are directories inside {name}: {}",
            names.join(", ")
        ));
    }
    if files.is_empty() {
        return Err(format!("{name} holds no .yaml, .yml or .json files").into());
    }

    files.iter().try_for_each(|file| {
        let text = fs::read_to_string(file).map_err(|error| format!("cannot read {}: {error}", file.display()))?;
        texts.push((file.display().to_string(), text));
        Ok(())
    })
}

fn is_hidden(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|name| name.as_encoded_bytes().starts_with(b"."))
}

fn is_configuration(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| ["yaml", "yml", "json"].iter().any(|known| extension == *known))
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn document(text: &str) -> Document {
        Document::merge(vec![("uppy.yaml".into(), text.into())]).unwrap()
    }

    fn problem(texts: &[&str]) -> String {
        let texts = texts
            .iter()
            .enumerate()
            .map(|(number, text)| (format!("{number}.yaml"), (*text).to_owned()))
            .collect();

        Document::merge(texts).unwrap_err().message
    }

    #[test]
    fn values_keep_the_type_they_are_written_with() {
        let document = document(
            "version: 1\nscope: a\nmonitors:\n  - {a: yes, b: 'true', c: true, d: 0755, e: 1_000, f: 12:30, g: ~, h: 2.5, i: 2026-01-31}\n",
        );

        assert_eq!(
            document.to_json()["monitors"][0],
            json!({
                "a": "yes", "b": "true", "c": true, "d": "0755", "e": "1_000", "f": "12:30", "g": null, "h": 2.5,
                "i": "2026-01-31",
            })
        );
    }

    #[test]
    fn json_is_read_with_its_lines() {
        let document = document(
            "{\n\t\"version\": 1,\n\t\"managed_by\": {\"tool\": \"x\", \"scope\": \"a\\/b \\ud83d\\ude00\"},\n\t\"monitors\": [\n\t\t{\"key\":\"a\"}\n\t]\n}",
        );

        assert_eq!(document.to_json()["managed_by"]["scope"], "a/b \u{1f600}");
        let (place, name) = document.locate("monitors[0].key");
        assert_eq!(place.unwrap().line, 5);
        assert_eq!(name, "monitors \"a\", key");
    }

    #[test]
    fn files_that_no_one_can_mean_are_refused() {
        assert!(problem(&["version: 1\nversion: 1"]).contains("0.yaml:2: `version` is here twice, also on line 1"));
        assert!(problem(&["a: {<<: {x: 1, x: 2}}"]).contains("0.yaml:1: duplicate"));
        assert!(problem(&["version: 1\nscope: a\n---\nversion: 1"]).contains("0.yaml"));
        assert!(problem(&["version: 1\nscope: a\nmonitors:"]).contains("has to be a list"));
        assert!(problem(&["- a"]).contains("holds fields"));
        assert!(problem(&["version: 1\nscope: !env a"]).contains("0.yaml:2"));
        assert!(problem(&["version: 1"]).contains("`scope` is missing"));
        assert!(problem(&["scope: a"]).contains("`version` is missing"));
        assert!(problem(&["version: 1\nscope: a", "scope: b"]).contains("1.yaml:1: `scope` can be in one file only"));
        assert!(problem(&["version: 1\nscope: a\noptions: {expect: x}"]).contains("--expect"));
    }

    #[test]
    fn aliases_cannot_blow_up_a_file() {
        let mut bomb =
            String::from("version: 1\nscope: a\nmonitors:\n  - key: a\n    a0: &a0 [x, x, x, x, x, x, x, x, x, x]\n");
        for level in 1..8 {
            let previous = format!("*a{}, ", level - 1).repeat(10);
            bomb += &format!("    a{level}: &a{level} [{}]\n", previous.trim_end_matches(", "));
        }

        assert!(problem(&[&bomb]).contains("0.yaml:"));
    }

    #[test]
    fn a_thousand_items_may_share_their_fields() {
        let items: String = (0..1000).map(|n| format!("  - {{key: m{n}, <<: *shared}}\n")).collect();
        let document = document(&format!(
            "version: 1\nscope: a\nmonitors:\n  - &shared\n    interval_seconds: 300\n{items}"
        ));

        assert_eq!(document.to_json()["monitors"][1000]["interval_seconds"], 300);
    }

    #[test]
    fn a_place_is_found_as_far_as_the_path_goes() {
        let document = document(
            "version: 1\nscope: a\ndefaults:\n  monitors:\n    interval_seconds: 1\nmonitors:\n  - key: a\n    probe:\n      type: http\n",
        );
        let line = |path| document.locate(path).0.map(|place| place.line);

        assert_eq!(line("monitors[0].probe.type"), Some(9));
        assert_eq!(line("monitors[0].probe.url"), Some(8));
        assert_eq!(line("monitors[0].name"), Some(7));
        assert_eq!(line("monitors[0].interval_seconds"), Some(5));
        assert_eq!(line("managed_by.scope"), Some(2));
        assert_eq!(line("options.prune"), None);
    }
}
