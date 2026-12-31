//! Reading the files, and `uppy validate`.

mod common;

use common::{Directory, SHOP, planned, reply, run, uppy, uppy_at};
use serde_json::json;

#[test]
fn a_right_file_is_fine() {
    let files = Directory::with("uppy.yaml", SHOP);

    run(&mut uppy(&files, &["validate"])).ends_with(0).prints("1 monitors");
}

#[test]
fn wrong_usage_ends_with_1() {
    let files = Directory::new();

    run(&mut uppy(&files, &["plan", "--no-such-option"])).ends_with(1);
    run(&mut uppy(&files, &["no-such-command"])).ends_with(1);
    run(&mut uppy(&files, &[])).ends_with(1);
    run(&mut uppy(&files, &["--help"])).ends_with(0);
    run(&mut uppy(&files, &["--version"])).ends_with(0);
    run(&mut uppy(&files, &["validate"])).ends_with(1).says("uppy.yaml");
}

#[test]
fn a_directory_is_one_document() {
    let files = Directory::with("uppy/b.yaml", SHOP);
    files.write(
        "uppy/a.yml",
        "monitors:\n  - {key: blog, name: Blog, probe: {type: ping, host: example.com}}",
    );
    files.write("uppy/c.json", r#"{"services": []}"#);
    files.write("uppy/.hidden.yaml", "nonsense");
    files.write("uppy/notes.txt", "nonsense");
    files.write("uppy/old/shop.yaml", SHOP);
    let server = common::Server::new(|_| reply(200, planned(json!([]), false)));

    run(&mut uppy_at(&server, &files, &["plan", "-f", "uppy"]))
        .ends_with(0)
        .says("Not read, as they are directories inside uppy: uppy/old");

    let body = &server.requests()[0].body;
    assert_eq!(
        *body,
        json!({
            "version": 1,
            "managed_by": {"tool": "uppy", "scope": "production"},
            "options": {},
            "monitors": [
                {"key": "blog", "name": "Blog", "probe": {"type": "ping", "host": "example.com"}},
                {"key": "shop", "name": "Shop", "probe": {"type": "http", "url": "https://shop.example.com"}},
            ],
            "services": [],
        })
    );
}

#[test]
fn a_key_that_is_used_twice_is_refused_with_both_places() {
    let files = Directory::with("uppy/a.yaml", SHOP);
    files.write("uppy/b.yaml", "\nmonitors:\n  - name: Another\n    key: shop\n");

    for command in ["validate", "plan"] {
        run(&mut uppy(&files, &[command, "-f", "uppy"]))
            .ends_with(1)
            .says("uppy/b.yaml:4: the key \"shop\" is used twice in `monitors`, also in uppy/a.yaml:4");
    }
}

#[test]
fn what_counts_for_everything_is_in_one_file() {
    let files = Directory::with(
        "uppy/a.yaml",
        &format!("{SHOP}defaults: {{monitors: {{retries: 1}}}}\n"),
    );
    files.write("uppy/b.yaml", "version: 1\ndefaults: {monitors: {retries: 2}}\n");

    run(&mut uppy(&files, &["validate", "-f", "uppy"]))
        .ends_with(1)
        .says("uppy/b.yaml:2: `defaults` can be in one file only, and is also in uppy/a.yaml:9");
}

#[test]
fn validate_names_every_mistake_and_where_it_is() {
    let files = Directory::with(
        "uppy.yaml",
        "\
version: 1
scope: production
defaults:
  notification_channels: {kind: email}
monitors:
  - key: shop
    name: Shop
    intervall_seconds: 300
    interval_seconds: \"300\"
    tags: [{name: web, color: red}]
    probe: {type: http}
  - key: blog
    name: Blog
    probe: {type: htp}
notification_channels:
  - {key: ops, name: Ops, to: ops@example.com}
maintenance_windows:
  - {key: patches, title: Patches, duration_minutes: 10}
  - {key: weekly, title: Weekly, recurrence: {frequency: weekly, weekdays: [sunday, sunday], start_time: \"3:00\", duration_minutes: 60}}
",
    );

    let ran = run(&mut uppy(&files, &["validate"]));

    ran.ends_with(1)
        .says("uppy.yaml:8: monitors \"shop\", intervall_seconds: there is no such field; did you mean `interval_seconds`?")
        .says("uppy.yaml:9: monitors \"shop\", interval_seconds: has to be a whole number")
        .says("uppy.yaml:10: monitors \"shop\", tags[0]: has to be text")
        .says("uppy.yaml:11: monitors \"shop\", probe: needs `url`")
        .says("uppy.yaml:14: monitors \"blog\", probe.type: has to be one of http, tcp")
        .says("uppy.yaml:18: maintenance_windows \"patches\", duration_minutes: there is no such field")
        .says("uppy.yaml:19: maintenance_windows \"weekly\", recurrence.weekdays[1]: is here twice")
        .says("uppy.yaml:19: maintenance_windows \"weekly\", recurrence.start_time: is not written as it should be");
    assert!(!ran.stderr.contains("ops"), "{}", ran.stderr);
}

#[test]
fn a_variable_goes_into_a_secret_and_nowhere_else() {
    let files = Directory::with(
        "uppy.yaml",
        "\
version: 1
scope: production
monitors:
  - key: shop
    name: ${env:NAME}
    probe:
      type: http
      url: https://shop.example.com
      headers: [{name: X-Key, value: \"${env:HEADER}\"}]
      auth: {type: bearer, token: \"${env:UPPYBASE_API_KEY}\"}
notification_channels:
  - {key: chat, name: Chat, kind: slack, webhook_url: \"${env:not a name}\"}
",
    );

    run(&mut uppy(&files, &["validate"]))
        .ends_with(1)
        .says("uppy.yaml:5: `monitors[].name` holds no secret")
        .says("uppy.yaml:10: UPPYBASE_API_KEY is for uppy itself")
        .says(
            "uppy.yaml:12: `notification_channels[].webhook_url` holds a variable that is not written as ${env:NAME}",
        );
}

#[test]
fn validate_needs_neither_server_nor_variables() {
    let files = Directory::with(
        "uppy.yaml",
        "version: 1\nscope: a\nnotification_channels:\n  - {key: chat, name: Chat, kind: apprise, url: \"${env:A}\", config_key: \"${env:B}\"}\n",
    );

    run(&mut uppy(&files, &["validate"])).ends_with(0);
}
