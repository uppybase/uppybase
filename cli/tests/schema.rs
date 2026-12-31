//! The JSON schema for editors and `uppy validate`, made from the API reference and what `apply` does differently.
//!
//! After a change to the API or the contract: `UPDATE_SCHEMA=1 cargo test --test schema`.

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

use serde_json::{Map, Value, json};

/// The keywords `src/schema.rs` checks, and those that only inform.
const KEYWORDS: [&str; 24] = [
    "$ref",
    "type",
    "const",
    "enum",
    "oneOf",
    "properties",
    "required",
    "additionalProperties",
    "minProperties",
    "items",
    "minItems",
    "maxItems",
    "uniqueItems",
    "minLength",
    "maxLength",
    "pattern",
    "minimum",
    "maximum",
    "description",
    "default",
    "examples",
    "example",
    "format",
    "writeOnly",
];

const KINDS: [(&str, &str, &str); 5] = [
    (
        "notification_channels",
        "NotificationChannel",
        "NotificationChannelInput",
    ),
    ("monitors", "Monitor", "MonitorInput"),
    ("services", "Service", "ServiceInput"),
    ("status_pages", "StatusPage", "StatusPageInput"),
    ("maintenance_windows", "MaintenanceWindow", "MaintenanceWindowInput"),
];

/// Defaults cannot hold what makes an item that one item.
const NEVER_A_DEFAULT: [&str; 7] = ["key", "adopt_id", "probe", "name", "title", "slug", "custom_domain"];

fn root(path: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(path)
}

fn api() -> Map<String, Value> {
    let text = fs::read_to_string(root("../resources/openapi.json")).unwrap();
    let api: Value = serde_json::from_str(&text).unwrap();

    api["components"]["schemas"].as_object().unwrap().clone()
}

fn key() -> Value {
    json!({"$ref": "#/$defs/Key"})
}

fn keys(description: &str) -> Value {
    json!({"type": "array", "items": key(), "description": description})
}

fn remove(object: &mut Value, names: &[&str]) {
    for name in names {
        let removed = object["properties"].as_object_mut().unwrap().shift_remove(*name);
        assert!(removed.is_some(), "the API no longer has {name}");
        if let Some(required) = object["required"].as_array_mut() {
            required.retain(|required| required != name);
        }
    }
}

fn describe(object: &mut Value, texts: &[(&str, &str)]) {
    for (name, text) in texts {
        let field = &mut object["properties"][*name];
        assert!(field.is_object(), "the API no longer has {name}");
        field["description"] = json!(text);
    }
}

/// `id` becomes `key` where a document refers to something else.
fn refer_by_key(object: &mut Value, description: &str) {
    remove(object, &["id"]);
    let properties = object["properties"].as_object_mut().unwrap();
    let mut field = key();
    field["description"] = json!(description);
    properties.shift_insert(0, "key".into(), field);
    let required = object.as_object_mut().unwrap().entry("required").or_insert(json!([]));
    required.as_array_mut().unwrap().insert(0, json!("key"));
}

/// Turns the bodies of the API into the items of a document, as section 2 of the contract says.
fn items(api: &mut Map<String, Value>) {
    for (_, item, input) in KINDS {
        let mut schema = api[input].clone();
        remove(&mut schema, &["key", "managed_by"]);
        let properties = schema["properties"].as_object_mut().unwrap();
        let mut key = key();
        key["description"] =
            json!("What uppybase knows it by from now on. Another key is another record, so do not change it.");
        properties.shift_insert(0, "key".into(), key);
        properties.insert(
            "adopt_id".into(),
            json!({
                "$ref": "#/$defs/Id",
                "description": "The id of an existing record to take over, with its history. Needed once, for a record without a key.",
            }),
        );
        schema["required"].as_array_mut().unwrap().insert(0, json!("key"));
        api.insert(item.into(), schema);
    }

    let monitor = &mut api["Monitor"];
    remove(monitor, &["notification_channel_ids"]);
    monitor["properties"]["tags"]["items"] = json!({"type": "string", "minLength": 1, "maxLength": 32});
    monitor["properties"]["notification_channels"] =
        keys("Exactly these channels, by key; [] alerts nobody. Every channel when left out.");
    describe(
        monitor,
        &[
            ("tags", "Tags by name, created when new. None when left out."),
            ("group", "A group by name, created when new. None when left out."),
            (
                "environment",
                "An environment by name, such as Production, created when new. None when left out.",
            ),
            (
                "alert_all_channels",
                "Alert every channel, also ones added later. That is the default; not together with `notification_channels`.",
            ),
            (
                "paused",
                "Whether it is paused. Left as it is when left out, so a pause during an outage stays.",
            ),
        ],
    );

    let channel = &mut api["NotificationChannel"];
    remove(channel, &["backup_channel_id"]);
    channel["properties"]["backup_channel"] = json!({
        "oneOf": [key(), {"type": "null"}],
        "description": "The key of the channel that gets an alert this one could not deliver. None when left out.",
    });
    describe(
        channel,
        &[
            ("enabled", "Whether it is on. Left as it is when left out."),
            (
                "rate_limit",
                "At most `count` alerts per `window_seconds`; the rest comes in one summary. 30 per 600 seconds when left out, `null` for no limit.",
            ),
            (
                "retry_attempts",
                "How often one alert is tried before it counts as failed. 3 when left out.",
            ),
        ],
    );

    describe(
        &mut api["Service"],
        &[(
            "muted",
            "Whether to send nothing about the service itself. Left as it is when left out.",
        )],
    );
    refer_by_key(
        &mut api["Service"]["properties"]["depends_on"]["items"],
        "The key of the service.",
    );
    let role = &mut api["ServiceRoleInput"];
    remove(role, &["id"]);
    refer_by_key(&mut role["properties"]["monitors"]["items"], "The key of the monitor.");

    let page = &mut api["StatusPage"];
    remove(page, &["monitor_ids"]);
    page["properties"]["monitors"] = keys("The monitors to show, by key and in this order. None when left out.");
    describe(
        page,
        &[
            ("services", "The services to show, in this order. None when left out."),
            ("theme", "`auto` when left out."),
            ("published", "Whether visitors can see it. Left as it is when left out."),
        ],
    );
    refer_by_key(&mut api["PageServiceInput"], "The key of the service.");
    let role = &mut api["PageServiceRoleInput"];
    remove(role, &["id"]);
    role["required"] = json!(["kind"]);
    let properties = role["properties"].as_object_mut().unwrap();
    properties.shift_insert(0, "kind".into(), json!({"$ref": "#/$defs/RoleKind"}));
    properties.shift_insert(
        1,
        "name".into(),
        json!({"type": ["string", "null"], "maxLength": 64, "description": "The name of the role, when it has one."}),
    );

    let window = &mut api["MaintenanceWindow"];
    remove(window, &["duration_minutes", "monitor_ids", "monitor_keys"]);
    window["properties"]["monitors"] = keys("Monitors to cover by key, on top of what the `selector` matches.");
    describe(
        window,
        &[
            ("starts_at", "Required without `recurrence`."),
            ("ends_at", "After `starts_at`. Required without `recurrence`."),
        ],
    );
    describe(
        &mut api["MaintenanceSelectorInput"],
        &[(
            "services",
            "Services by key, for the monitors that play a role in them.",
        )],
    );
}

fn defaults(api: &Map<String, Value>) -> Value {
    let kinds: Map<String, Value> = KINDS
        .iter()
        .map(|(kind, item, _)| {
            let mut properties = api[*item]["properties"].as_object().unwrap().clone();
            properties.retain(|name, _| !NEVER_A_DEFAULT.contains(&name.as_str()));

            ((*kind).to_owned(), json!({"type": "object", "properties": properties}))
        })
        .collect();

    json!({
        "type": "object",
        "description": "Fields for every item of a kind that does not name them itself. Lists are replaced, not joined.",
        "properties": kinds,
    })
}

fn document(api: &Map<String, Value>) -> Map<String, Value> {
    let kinds: Vec<&str> = KINDS.iter().map(|(kind, ..)| *kind).collect();
    let mut properties = json!({
        "$schema": {"type": "string"},
        "version": {"const": 1, "description": "The version of this format."},
        "scope": {
            "type": "string",
            "minLength": 1,
            "maxLength": 128,
            "description": "The name of this configuration, such as `production`. uppy finds back what it made by it, so do not change it.",
        },
        "managed_by": {
            "$ref": "#/$defs/ManagedBy",
            "description": "Instead of `scope`, for a document that another tool makes.",
        },
        "options": {
            "type": "object",
            "description": "The options of `uppy apply` do the same and go first.",
            "properties": {
                "prune": {
                    "enum": ["none", "pause", "delete"],
                    "default": "none",
                    "description": "What to do with what this scope made and is no longer in the files.",
                },
                "max_prunes": {"type": "integer", "minimum": 0, "maximum": 5000, "default": 20},
                "allow_empty": {"type": "array", "items": {"enum": kinds}, "default": []},
                "adopt": {"enum": ["none", "unmanaged", "any"], "default": "none"},
            },
        },
        "defaults": defaults(api),
    });
    for (kind, item, _) in KINDS {
        properties[kind] = json!({"type": "array", "items": {"$ref": format!("#/$defs/{item}")}});
    }

    let Value::Object(schema) = json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "title": "uppy",
        "description": "The configuration of uppybase, for `uppy plan` and `uppy apply`.",
        "type": "object",
        "properties": properties,
    }) else {
        unreachable!()
    };

    schema
}

fn references(schema: &Value, found: &mut BTreeSet<String>) {
    match schema {
        Value::Object(fields) => {
            if let Some(name) = schema["$ref"].as_str() {
                found.insert(name.rsplit('/').next().unwrap().to_owned());
            }
            fields.values().for_each(|value| references(value, found));
        }
        Value::Array(items) => items.iter().for_each(|item| references(item, found)),
        _ => {}
    }
}

/// Fields nobody knows are refused at every level, and definitions live where JSON Schema has them.
fn finish(schema: &mut Value) {
    match schema {
        Value::Object(fields) => {
            fields.shift_remove("discriminator");
            fields.values_mut().for_each(finish);

            if let Some(Value::String(reference)) = fields.get_mut("$ref") {
                *reference = reference.replace("#/components/schemas/", "#/$defs/");
            }
            if fields.get("properties").is_some_and(Value::is_object) && !fields.contains_key("additionalProperties") {
                fields.insert("additionalProperties".into(), json!(false));
            }
        }
        Value::Array(items) => items.iter_mut().for_each(finish),
        _ => {}
    }
}

fn generated() -> Value {
    let mut api = api();
    items(&mut api);
    let mut schema = Value::Object(document(&api));

    let mut needed = BTreeSet::new();
    references(&schema, &mut needed);
    loop {
        let mut more = needed.clone();
        needed.iter().for_each(|name| references(&api[name], &mut more));
        if more == needed {
            break;
        }
        needed = more;
    }

    schema["$defs"] = needed.iter().map(|name| (name.clone(), api[name].clone())).collect();
    finish(&mut schema);

    schema
}

fn each_schema(schema: &Value, visit: &mut impl FnMut(&Map<String, Value>)) {
    let fields = schema.as_object().expect("a schema is an object");
    visit(fields);

    for name in ["properties", "$defs"] {
        for schema in fields
            .get(name)
            .and_then(Value::as_object)
            .into_iter()
            .flat_map(Map::values)
        {
            each_schema(schema, visit);
        }
    }
    for schema in fields.get("oneOf").and_then(Value::as_array).into_iter().flatten() {
        each_schema(schema, visit);
    }
    if let Some(items) = fields.get("items") {
        each_schema(items, visit);
    }
}

#[test]
fn the_schema_follows_the_api() {
    let expected = serde_json::to_string_pretty(&generated()).unwrap() + "\n";
    let file = root("schema/uppy.schema.json");

    if std::env::var_os("UPDATE_SCHEMA").is_some() {
        fs::write(&file, &expected).unwrap();
    }

    assert!(
        fs::read_to_string(&file).unwrap() == expected,
        "schema/uppy.schema.json is out of date: run UPDATE_SCHEMA=1 cargo test --test schema"
    );
}

#[test]
fn uppy_validate_knows_every_keyword_of_the_schema() {
    let mut schema = generated();
    let top = schema.as_object_mut().unwrap();
    top.shift_remove("$schema");
    top.shift_remove("title");

    each_schema(&schema, &mut |fields| {
        for keyword in fields.keys().filter(|keyword| *keyword != "$defs") {
            assert!(KEYWORDS.contains(&keyword.as_str()), "{keyword} is not checked");
        }
        if let Some(pattern) = fields.get("pattern").and_then(Value::as_str) {
            regex_lite::Regex::new(pattern).unwrap();
        }
    });
}

/// A new secret in the API has to be added to `src/secrets.rs`, or to the exceptions here.
#[test]
fn every_secret_field_can_take_a_variable() {
    let source = fs::read_to_string(root("src/secrets.rs")).unwrap();
    let not_secret = [
        "topic",
        "device",
        "emergency",
        "homeserver",
        "room_id",
        "tags",
        "username",
    ];
    let schema = generated();
    let mut secrets = BTreeSet::new();

    for item in ["NotificationChannel", "HttpHeader", "HttpBasicAuth", "HttpBearerAuth"] {
        for (name, field) in schema["$defs"][item]["properties"].as_object().unwrap() {
            if field["writeOnly"] == true && !not_secret.contains(&name.as_str()) {
                secrets.insert(name.clone());
            }
        }
    }

    let listed: BTreeSet<String> = source
        .lines()
        .filter_map(|line| line.trim().strip_prefix("\"")?.strip_suffix("\","))
        .filter(|path| path.contains("[]."))
        .map(|path| path.rsplit('.').next().unwrap().to_owned())
        .collect();
    assert_eq!(secrets, listed);
}
