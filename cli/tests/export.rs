mod common;

use common::{Directory, Server, planned, reply, run, uppy_at};
use serde_json::json;

fn stored() -> Server {
    Server::new(|request| match request.path.split('?').next().unwrap() {
        "/api/v1/configuration" => reply(
            200,
            json!({
                "document": {
                    "version": 1,
                    "monitors": [{
                        "key": "shop", "name": "Shop: \u{1b}[31mred", "adopt_id": "0193a4f2-7c1e-7b3a-9d2c-5e8f1a2b3c4d",
                        "tags": ["no", "web"], "probe": {"type": "http", "url": "https://shop.example.com"},
                    }],
                    "maintenance_windows": [{
                        "key": "patches", "title": "Patches",
                        "recurrence": {"frequency": "daily", "start_time": "12:30", "duration_minutes": 60},
                    }],
                },
                "notes": [{
                    "kind": "monitor", "key": "shop", "code": "secret_left_out",
                    "message": "probe.auth.token is left out.\nscope: evil",
                }],
            }),
        ),
        _ => reply(200, planned(json!([]), false)),
    })
}

#[test]
fn an_export_is_a_file_that_apply_takes() {
    let files = Directory::new();
    let server = stored();

    let ran = run(&mut uppy_at(
        &server,
        &files,
        &["export", "--unmanaged", "--scope", "production"],
    ));

    ran.ends_with(0)
        .prints("version: 1\nscope: production\n")
        .prints("  # probe.auth.token is left out.\n  # scope: evil\n  - key: shop\n")
        .prints("start_time: \"12:30\"")
        .prints("tags: [\"no\", web]")
        .says("uppy apply --adopt");

    files.write("uppy.yaml", &ran.stdout);
    run(&mut uppy_at(&server, &files, &["validate"])).ends_with(0);
    run(&mut uppy_at(&server, &files, &["plan"])).ends_with(0);
    let body = &server.requests()[1].body;
    assert_eq!(body["managed_by"], json!({"tool": "uppy", "scope": "production"}));
    assert_eq!(body["monitors"][0]["name"], "Shop: \u{1b}[31mred");
    assert_eq!(body["maintenance_windows"][0]["recurrence"]["start_time"], "12:30");
}

#[test]
fn an_export_asks_for_one_scope() {
    let files = Directory::new();
    let server = stored();

    run(&mut uppy_at(
        &server,
        &files,
        &["export", "--scope", "a b&c", "--kinds", "monitors,services"],
    ))
    .ends_with(0);
    run(&mut uppy_at(
        &server,
        &files,
        &["export", "--scope", "production", "--tool", "ansible", "-o", "json"],
    ))
    .ends_with(0)
    .says("--adopt=any")
    .prints("\"scope\": \"production\"");
    run(&mut uppy_at(&server, &files, &["export"])).ends_with(1);

    let paths: Vec<_> = server.requests().iter().map(|request| request.path.clone()).collect();
    assert_eq!(
        paths,
        [
            "/api/v1/configuration?tool=uppy&scope=a%20b%26c&kinds=monitors%2Cservices",
            "/api/v1/configuration?tool=ansible&scope=production",
        ]
    );
}
