use laravel::inertia;
use serde_json::json;

/// Flashes a one-time message for the next page. The frontend translates `key`, so no wording lives here.
pub fn success(key: &str, name: &str) -> laravel::Result<()> {
    flash("success", key, name, None)
}

/// Something neutral happened that is worth confirming.
pub fn info(key: &str, name: &str) -> laravel::Result<()> {
    flash("info", key, name, None)
}

/// The action worked, but leaves things in a state the person should be aware of.
pub fn warning(key: &str, name: &str) -> laravel::Result<()> {
    flash("warning", key, name, None)
}

pub fn error(key: &str, name: &str, detail: impl ToString) -> laravel::Result<()> {
    flash("error", key, name, Some(detail.to_string()))
}

/// What an import file brought in, when it held services next to its monitors.
pub fn imported(monitors: usize, services: usize) -> laravel::Result<()> {
    inertia::flash(
        "toast",
        json!({
            "kind": "success",
            "key": "monitors_and_services_imported",
            "name": monitors.to_string(),
            "services": services,
            "detail": null,
        }),
    )
}

fn flash(kind: &str, key: &str, name: &str, detail: Option<String>) -> laravel::Result<()> {
    inertia::flash(
        "toast",
        json!({ "kind": kind, "key": key, "name": name, "detail": detail }),
    )
}
