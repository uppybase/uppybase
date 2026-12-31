//! Everything uppy says goes through here, so no secret it filled in can slip out.

use std::io::{self, BufRead, IsTerminal, Write};
use std::sync::Mutex;

use serde_json::Value;

const MASK: &str = "***";

static SECRETS: Mutex<Vec<String>> = Mutex::new(Vec::new());

#[derive(Clone, Copy)]
pub enum Color {
    Red = 31,
    Green = 32,
    Yellow = 33,
}

/// From now on this text is replaced wherever it would be shown.
pub fn hide(secret: &str) {
    if secret.is_empty() {
        return;
    }

    let in_json = Value::from(secret).to_string();
    let mut secrets = SECRETS.lock().expect("nothing panics while it holds the secrets");
    secrets.extend([secret.to_owned(), in_json[1..in_json.len() - 1].to_owned()]);
    // A secret that holds another one has to go first, or the rest of it would stay behind.
    secrets.sort_by_key(|secret| std::cmp::Reverse(secret.len()));
    secrets.dedup();
}

pub fn mask(text: &str) -> String {
    let secrets = SECRETS.lock().expect("nothing panics while it holds the secrets");

    secrets
        .iter()
        .fold(text.to_owned(), |text, secret| text.replace(secret, MASK))
}

fn mask_json(value: &Value) -> Value {
    match value {
        Value::String(text) => Value::String(mask(text)),
        Value::Array(items) => items.iter().map(mask_json).collect(),
        Value::Object(fields) => fields
            .iter()
            .map(|(name, value)| (mask(name), mask_json(value)))
            .collect(),
        other => other.clone(),
    }
}

/// A value as compact JSON, without secrets.
pub fn compact(value: &Value) -> String {
    mask_json(value).to_string()
}

/// A result.
pub fn print(text: &str) {
    write(&mut io::stdout().lock(), text, None);
}

pub fn print_in(color: Color, text: &str) {
    write(&mut io::stdout().lock(), text, Some(color));
}

pub fn print_json(value: &Value) {
    let text = serde_json::to_string_pretty(&mask_json(value)).unwrap_or_default();

    print(&text);
}

/// A message about the work, which a script that reads the result does not want.
pub fn note(text: &str) {
    write(&mut io::stderr().lock(), text, None);
}

pub fn warn(text: &str) {
    write(
        &mut io::stderr().lock(),
        &format!("warning: {text}"),
        Some(Color::Yellow),
    );
}

pub fn error(text: &str) {
    write(&mut io::stderr().lock(), &format!("error: {text}"), Some(Color::Red));
}

pub fn is_interactive() -> bool {
    io::stdin().is_terminal() && io::stderr().is_terminal()
}

pub fn ask(question: &str) -> String {
    let mut stderr = io::stderr().lock();
    let _ = write!(stderr, "{} ", shown(question));
    let _ = stderr.flush();
    let mut answer = String::new();
    let _ = io::stdin().lock().read_line(&mut answer);

    answer.trim().to_owned()
}

/// Nobody is helped by a panic over a closed pipe, as in `uppy plan | head`.
fn write<S: Write + IsTerminal>(stream: &mut S, text: &str, color: Option<Color>) {
    let text = shown(text);

    let _ = match color {
        Some(color) if stream.is_terminal() && wants_color() => {
            writeln!(stream, "\x1b[{}m{text}\x1b[0m", color as u8)
        }
        _ => writeln!(stream, "{text}"),
    };
}

fn wants_color() -> bool {
    let is_set = |name| std::env::var_os(name).is_some_and(|value| !value.is_empty());

    !is_set("NO_COLOR") && std::env::var_os("TERM").is_none_or(|term| term != "dumb")
}

/// Names come from the server and from files: one must not be able to steer the terminal.
fn shown(text: &str) -> String {
    mask(text)
        .chars()
        .map(|character| match character {
            '\n' => '\n',
            character if character.is_control() => ' ',
            character => character,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn secrets_are_masked_everywhere() {
        hide("console-secret");
        hide("console-secret-longer");
        hide("console\"quoted");

        assert_eq!(shown("a console-secret-longer b console-secret"), "a *** b ***");
        assert_eq!(
            mask_json(&json!({"console-secret": ["x console\"quoted", 1]})),
            json!({"***": ["x ***", 1]})
        );
    }

    #[test]
    fn text_cannot_steer_the_terminal() {
        assert_eq!(shown("a\x1b[2Jb\nc\r"), "a [2Jb\nc ");
    }
}
