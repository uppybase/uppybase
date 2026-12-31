//! Checks a document against the bundled JSON schema, the same one editors use.
//!
//! Only the keywords that schema has are known here; `tests/schema.rs` makes sure there are no others.

use regex_lite::Regex;
use serde_json::Value;

use crate::document::{Content, Document, Node, Place, Problem};
use crate::secrets::has_variable;

const SCHEMA: &str = include_str!("../schema/uppy.schema.json");

pub fn check(document: &Document) -> Vec<Problem> {
    let schema: Value = serde_json::from_str(SCHEMA).expect("the bundled schema is JSON");
    let mut checker = Checker {
        document,
        schema: &schema,
        problems: Vec::new(),
    };
    checker.node(&with_defaults(&document.root), &schema, "");

    checker.problems
}

/// What a kind has as defaults counts for its items, also for a field they need.
fn with_defaults(root: &Node) -> Node {
    let mut root = root.clone();
    let Some(defaults) = root.get("defaults").cloned() else {
        return root;
    };
    let Content::Map(kinds) = &mut root.content else {
        return root;
    };

    for kind in kinds {
        let fields = defaults.get(&kind.name).map(Node::fields).unwrap_or_default();
        let Content::List(items) = &mut kind.value.content else {
            continue;
        };
        for item in items {
            let missing: Vec<_> = fields
                .iter()
                .filter(|field| item.get(&field.name).is_none())
                .cloned()
                .collect();
            if let Content::Map(own) = &mut item.content {
                own.extend(missing);
            }
        }
    }

    root
}

struct Checker<'a> {
    document: &'a Document,
    schema: &'a Value,
    problems: Vec<Problem>,
}

impl<'a> Checker<'a> {
    fn node(&mut self, node: &Node, schema: &'a Value, path: &str) {
        let schema = self.resolve(schema);

        if let Some(choices) = schema["oneOf"].as_array() {
            self.one_of(node, choices, path);
            return;
        }
        if !has_type(node, &schema["type"]) {
            self.report(node, path, &format!("has to be {}", types(&schema["type"])));
            return;
        }
        if let Some(expected) = schema.get("const").filter(|expected| node.to_json() != **expected) {
            self.report(node, path, &format!("has to be {expected}"));
        }
        if let Some(allowed) = schema["enum"]
            .as_array()
            .filter(|allowed| !allowed.contains(&node.to_json()))
        {
            self.report(node, path, &format!("has to be one of {}", listed(allowed)));
        }

        match &node.content {
            Content::Text(text) if !has_variable(text) => self.text(node, text, schema, path),
            Content::Number(number) => self.number(node, number.as_f64().unwrap_or_default(), schema, path),
            Content::List(items) => self.list(node, items, schema, path),
            Content::Map(_) => self.map(node, schema, path),
            _ => {}
        }
    }

    fn text(&mut self, node: &Node, text: &str, schema: &Value, path: &str) {
        let length = text.chars().count() as u64;

        if schema["minLength"].as_u64().is_some_and(|least| length < least) {
            self.report(node, path, "cannot be empty");
        }
        if let Some(most) = schema["maxLength"].as_u64().filter(|most| length > *most) {
            self.report(node, path, &format!("can have {most} characters at most"));
        }
        if let Some(pattern) = schema["pattern"].as_str() {
            let regex = Regex::new(pattern).expect("the bundled schema has patterns this library knows");
            if !regex.is_match(text) {
                self.report(
                    node,
                    path,
                    &format!("is not written as it should be: it has to match {pattern}"),
                );
            }
        }
    }

    fn number(&mut self, node: &Node, number: f64, schema: &Value, path: &str) {
        if let Some(least) = schema["minimum"].as_f64().filter(|least| number < *least) {
            self.report(node, path, &format!("has to be {least} or more"));
        }
        if let Some(most) = schema["maximum"].as_f64().filter(|most| number > *most) {
            self.report(node, path, &format!("has to be {most} or less"));
        }
    }

    fn list(&mut self, node: &Node, items: &[Node], schema: &'a Value, path: &str) {
        let length = items.len() as u64;

        if let Some(least) = schema["minItems"].as_u64().filter(|least| length < *least) {
            self.report(node, path, &format!("needs at least {least}"));
        }
        if let Some(most) = schema["maxItems"].as_u64().filter(|most| length > *most) {
            self.report(node, path, &format!("can hold {most} at most"));
        }
        if schema["uniqueItems"] == true {
            for (at, item) in items.iter().enumerate() {
                if items[..at].iter().any(|earlier| earlier.to_json() == item.to_json()) {
                    self.report(item, &format!("{path}[{at}]"), "is here twice");
                }
            }
        }
        if let Some(each) = schema.get("items") {
            for (at, item) in items.iter().enumerate() {
                self.node(item, each, &format!("{path}[{at}]"));
            }
        }
    }

    fn map(&mut self, node: &Node, schema: &'a Value, path: &str) {
        let Some(known) = schema["properties"].as_object() else {
            return;
        };

        for name in schema["required"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            if node.get(name).is_none() {
                self.report(node, path, &format!("needs `{name}`"));
            }
        }
        if schema["minProperties"]
            .as_u64()
            .is_some_and(|least| (node.fields().len() as u64) < least)
        {
            self.report(node, path, "cannot be empty");
        }
        for field in node.fields() {
            let path = match path {
                "" => field.name.clone(),
                path => format!("{path}.{}", field.name),
            };
            match known.get(&field.name) {
                Some(schema) => self.node(&field.value, schema, &path),
                None => self.report_at(field.place, &path, &unknown_field(&field.name, known.keys())),
            }
        }
    }

    /// Picks the choice that was meant, as the problems of all of them together help nobody.
    fn one_of(&mut self, node: &Node, choices: &'a [Value], path: &str) {
        let choices: Vec<&Value> = choices.iter().map(|choice| self.resolve(choice)).collect();
        let (nothing, choices): (Vec<&Value>, Vec<&Value>) =
            choices.into_iter().partition(|choice| choice["type"] == "null");

        if !nothing.is_empty() && matches!(node.content, Content::Null) {
            return;
        }
        if let [only] = choices.as_slice() {
            self.node(node, only, path);
            return;
        }
        if !matches!(node.content, Content::Map(_)) {
            self.report(node, path, "has to hold fields");
            return;
        }

        let Some(kind) = node.get("type") else {
            self.report(node, path, "needs `type`");
            return;
        };
        let kinds: Vec<Value> = choices
            .iter()
            .map(|choice| choice["properties"]["type"]["const"].clone())
            .collect();
        match kinds.iter().position(|known| *known == kind.to_json()) {
            Some(meant) => self.node(node, choices[meant], path),
            None => self.report(
                kind,
                &format!("{path}.type"),
                &format!("has to be one of {}", listed(&kinds)),
            ),
        }
    }

    fn resolve(&self, schema: &'a Value) -> &'a Value {
        match schema["$ref"].as_str() {
            Some(reference) => {
                let name = reference.trim_start_matches("#/$defs/");
                self.resolve(&self.schema["$defs"][name])
            }
            None => schema,
        }
    }

    fn report(&mut self, node: &Node, path: &str, message: &str) {
        self.report_at(node.place, path, message);
    }

    fn report_at(&mut self, place: Place, path: &str, message: &str) {
        let is_known = |problem: &Problem| problem.place == Some(place) && problem.message.ends_with(message);

        // One wrong value in the defaults is wrong once, not for each item.
        if !self.problems.iter().any(is_known) {
            let (_, name) = self.document.locate(path);
            self.problems.push(Problem::at(place, format!("{name}: {message}")));
        }
    }
}

fn unknown_field<'k>(name: &str, known: impl Iterator<Item = &'k String>) -> String {
    let close = known
        .map(|known| (distance(name, known), known))
        .filter(|(distance, _)| *distance <= 2)
        .min();

    match close {
        Some((_, known)) => format!("there is no such field; did you mean `{known}`?"),
        None => concat!("uppy ", env!("CARGO_PKG_VERSION"), " knows no such field").into(),
    }
}

/// How many letters have to be added, removed or changed to get from one word to the other.
fn distance(from: &str, to: &str) -> usize {
    let to: Vec<char> = to.chars().collect();
    let mut row: Vec<usize> = (0..=to.len()).collect();

    for (line, letter) in from.chars().enumerate() {
        let mut diagonal = row[0];
        row[0] = line + 1;
        for (at, other) in to.iter().enumerate() {
            let replaced = diagonal + usize::from(letter != *other);
            diagonal = row[at + 1];
            row[at + 1] = replaced.min(row[at] + 1).min(diagonal + 1);
        }
    }

    row[to.len()]
}

fn names(types: &Value) -> Vec<&str> {
    match types {
        Value::String(name) => vec![name],
        Value::Array(names) => names.iter().filter_map(Value::as_str).collect(),
        _ => Vec::new(),
    }
}

fn has_type(node: &Node, types: &Value) -> bool {
    let names = names(types);
    let is = |name| names.contains(&name);

    names.is_empty()
        || match &node.content {
            Content::Null => is("null"),
            Content::Bool(_) => is("boolean"),
            Content::Number(number) => is("number") || is("integer") && !number.is_f64(),
            Content::Text(_) => is("string"),
            Content::List(_) => is("array"),
            Content::Map(_) => is("object"),
        }
}

fn types(types: &Value) -> String {
    let named: Vec<&str> = names(types)
        .into_iter()
        .map(|name| match name {
            "integer" => "a whole number",
            "number" => "a number",
            "boolean" => "true or false",
            "string" => "text (put quotes around it if it looks like something else)",
            "array" => "a list",
            "object" => "a map of fields",
            other => other,
        })
        .collect();

    named.join(" or ")
}

fn listed(values: &[Value]) -> String {
    let texts: Vec<String> = values
        .iter()
        .map(|value| value.as_str().map_or_else(|| value.to_string(), str::to_owned))
        .collect();

    texts.join(", ")
}
