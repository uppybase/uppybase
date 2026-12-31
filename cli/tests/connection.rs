//! The address, the key, redirects and versions.

mod common;

use common::{Directory, KEY, SHOP, Server, lost, planned, reply, run, uppy, uppy_at};
use serde_json::json;

#[test]
fn uppy_has_the_version_of_the_server_it_comes_with() {
    let root = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../Cargo.toml")).unwrap();
    let version = root.lines().find_map(|line| line.strip_prefix("version = ")).unwrap();

    assert_eq!(version.trim_matches('"'), env!("CARGO_PKG_VERSION"));
}

#[test]
fn version_asks_the_server_without_the_key() {
    let files = Directory::new();
    let server = Server::new(|_| reply(200, json!({"uppybase": "9.8.7"})));

    run(&mut uppy(&files, &["version"]))
        .ends_with(0)
        .prints(concat!("uppy ", env!("CARGO_PKG_VERSION")));
    run(&mut uppy_at(&server, &files, &["version"]))
        .ends_with(0)
        .prints("uppybase 9.8.7");

    let request = &server.requests()[0];
    assert!(request.is("GET", "/api/version"));
    assert_eq!(request.header("authorization"), None);
}

#[test]
fn the_key_comes_from_the_environment_or_a_file() {
    let files = Directory::with("uppy.yaml", SHOP);
    files.write("key", "uppy_from-a-file\n");
    let server = Server::new(|_| reply(200, planned(json!([]), false)));

    run(&mut uppy_at(&server, &files, &["plan"])).ends_with(0);
    run(&mut uppy_at(&server, &files, &["plan", "--api-key-file", "key"])).ends_with(0);
    run(uppy_at(&server, &files, &["plan"]).env_remove("UPPYBASE_API_KEY"))
        .ends_with(1)
        .says("UPPYBASE_API_KEY");
    run(uppy_at(&server, &files, &["plan"]).env("UPPYBASE_API_KEY", "hunter2 \n x")).hides("hunter2");
    run(uppy_at(&server, &files, &["plan"]).env_remove("UPPYBASE_URL"))
        .ends_with(1)
        .says("UPPYBASE_URL");

    let sent: Vec<_> = server
        .requests()
        .iter()
        .map(|request| request.header("authorization").unwrap().to_owned())
        .collect();
    assert_eq!(sent, [format!("Bearer {KEY}"), "Bearer uppy_from-a-file".into()]);
}

#[test]
fn the_key_does_not_follow_a_redirect() {
    let files = Directory::with("uppy.yaml", SHOP);
    let elsewhere = Server::new(|_| reply(200, json!({})));
    let to = format!("{}/api/v1/apply/preview", elsewhere.url());

    for status in [301, 302, 303, 307, 308] {
        let location = to.clone();
        let server = Server::new(move |_| reply(status, json!({})).header("Location", &location));

        run(&mut uppy_at(&server, &files, &["plan"]))
            .ends_with(1)
            .says(&format!("redirects to {to}"));
        run(&mut uppy_at(&server, &files, &["export", "--scope", "a"])).ends_with(1);
    }

    assert!(elsewhere.requests().is_empty());
}

#[test]
fn a_server_that_is_not_there_ends_with_4() {
    let files = Directory::with("uppy.yaml", SHOP);
    let server = Server::new(|_| lost());
    run(&mut uppy_at(&server, &files, &["plan"])).ends_with(4);
    server.go_away();
    run(&mut uppy_at(&server, &files, &["plan"]))
        .ends_with(4)
        .says("cannot reach");
    run(&mut uppy_at(&server, &files, &["version"])).ends_with(4);

    let behind_a_proxy = Server::new(|_| reply(502, json!(null)).text("<h1>Bad gateway</h1>"));
    run(&mut uppy_at(&behind_a_proxy, &files, &["plan"])).ends_with(4);
}

#[test]
fn a_field_the_server_does_not_know_comes_with_its_hint() {
    let files = Directory::with("uppy.yaml", SHOP);
    let server = Server::new(|_| {
        reply(
            422,
            json!({
                "message": "Unknown field.", "code": "invalid_document", "hint": "This is uppybase 0.9.3.",
                "errors": [{"path": "monitors[0].name", "message": "Unknown field.", "code": "unknown_field"}],
            }),
        )
    });

    run(&mut uppy_at(&server, &files, &["plan"]))
        .ends_with(1)
        .says("Unknown field.")
        .says("This is uppybase 0.9.3.");
}

#[test]
fn a_server_without_apply_says_its_version() {
    let files = Directory::with("uppy.yaml", SHOP);
    let server = Server::new(|request| match request.path.as_str() {
        "/api/version" => reply(200, json!({"uppybase": "0.9.3"})),
        _ => reply(404, json!({"message": "Not Found"})),
    });

    for arguments in [&["plan"][..], &["apply", "--yes"], &["export", "--scope", "a"]] {
        run(&mut uppy_at(&server, &files, arguments))
            .ends_with(1)
            .says("runs uppybase 0.9.3, which does not have");
    }

    let start = [
        "maintenance",
        "start",
        "--key",
        "a",
        "--title",
        "A",
        "--for",
        "5m",
        "--tag",
        "a",
    ];
    run(&mut uppy_at(&server, &files, &start))
        .ends_with(1)
        .says("runs uppybase 0.9.3, which does not have `maintenance` yet");
    let around = ["maintenance", "run", "--tag", "a", "--", "true"];
    run(&mut uppy_at(&server, &files, &around))
        .ends_with(125)
        .says("the command was not run: ")
        .says("runs uppybase 0.9.3, which does not have `maintenance` yet");

    let no_uppybase = Server::new(|_| reply(404, json!(null)).text("<h1>Nothing here</h1>"));
    run(&mut uppy_at(&no_uppybase, &files, &["plan"]))
        .ends_with(1)
        .says("there is no uppybase at");
}

#[test]
fn an_address_without_encryption_gets_a_warning() {
    let files = Directory::new();
    let server = Server::new(|_| reply(200, json!({"uppybase": "1.0.0"})));

    // The proxy keeps this off the network.
    let ran = run(uppy(&files, &["version", "--url", "http://uptime.example.com"]).env("http_proxy", server.url()));
    ran.says("warning: http://uptime.example.com is not encrypted");

    let local = run(&mut uppy_at(&server, &files, &["version"]));
    assert_eq!(local.stderr, "");
}

#[test]
fn a_wrong_key_says_where_to_look() {
    let files = Directory::with("uppy.yaml", SHOP);
    let server = Server::new(|_| reply(401, json!({"message": format!("Unknown key {KEY}.")})));

    run(&mut uppy_at(&server, &files, &["plan"]))
        .ends_with(1)
        .says("Unknown key ***. (status 401; check UPPYBASE_API_KEY)");
}
