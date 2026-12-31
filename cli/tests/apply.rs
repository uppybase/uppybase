//! `uppy plan` and `uppy apply`.

mod common;

use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use common::{Directory, SHOP, Server, lost, planned, reply, run, uppy_at};
use serde_json::{Value, json};

fn changes() -> Value {
    json!([
        {"kind": "monitor", "key": "shop", "name": "Shop", "action": "update", "changes": [
            {"field": "interval_seconds", "from": 60, "to": 300},
            {"field": "group", "from": null, "to": "Web"},
            {"field": "probe.auth.token", "secret": true},
        ]},
        {"kind": "monitor", "key": "blog", "name": "Blog\u{1b}[2J", "action": "create"},
        {"kind": "monitor", "key": "old", "name": "Old", "action": "orphaned"},
        {"kind": "satellite", "key": "moon", "action": "launch", "changes": [{"field": "speed", "from": 1, "to": 2}]},
        {"kind": "monitor", "key": "used", "action": "keep", "reason": "still_used"},
    ])
}

/// Plans these items and carries them out.
fn server(items: Value) -> Server {
    Server::new(move |request| {
        let mut answer = planned(items.clone(), true);
        answer["applied"] = json!(request.path == "/api/v1/apply");
        reply(200, answer)
    })
}

#[test]
fn a_plan_shows_what_changes_also_what_uppy_does_not_know() {
    let files = Directory::with("uppy.yaml", SHOP);
    let server = server(changes());

    let ran = run(&mut uppy_at(&server, &files, &["plan"]));

    ran.ends_with(0)
        .prints("~ update    monitor    shop  Shop\n      interval_seconds: 60 -> 300\n      group: none -> \"Web\"\n      probe.auth.token: changed (secret)")
        .prints("+ create    monitor    blog  Blog [2J")
        .prints("? orphaned  monitor    old   Old\n      no longer in the files")
        .prints("* launch    satellite  moon\n      speed: 1 -> 2")
        .prints("still used by something outside these files")
        .prints("Plan: 1 to create, 1 to update, 997 unchanged, 1 no longer in the files.")
        .says("--expect v1:abc");
    assert!(!ran.stdout.contains('\u{1b}'));
    assert_eq!(server.count("POST", "/apply/preview"), 1);
}

#[test]
fn the_exit_code_of_a_plan_follows_the_server() {
    let files = Directory::with("uppy.yaml", SHOP);
    let orphaned = json!([{"kind": "monitor", "key": "old", "action": "orphaned"}]);

    for (items, changed, code) in [(changes(), true, 2), (orphaned, false, 0), (json!([]), false, 0)] {
        let server = Server::new(move |_| reply(200, planned(items.clone(), changed)));
        run(&mut uppy_at(&server, &files, &["plan"])).ends_with(0);
        run(&mut uppy_at(&server, &files, &["plan", "--detailed-exitcode"])).ends_with(code);
    }
}

#[test]
fn pruning_tells_which_lists_the_files_do_not_have() {
    let files = Directory::with("uppy.yaml", SHOP);
    let orphans = json!([
        {"kind": "monitor", "key": "old", "action": "orphaned"},
        {"kind": "service", "key": "old", "action": "orphaned"},
        {"kind": "status_page", "key": "old", "action": "orphaned"},
    ]);
    let server = Server::new(move |_| reply(200, planned(orphans.clone(), false)));
    let said = |arguments: &[&str]| {
        run(&mut uppy_at(&server, &files, arguments))
            .ends_with(0)
            .stderr
            .clone()
    };

    let pages = "the files have no `status_pages`";
    let services = "the files have no `services`";
    assert!(!said(&["plan"]).contains("the files have no"));
    let paused = said(&["plan", "--prune"]);
    assert!(paused.contains(pages) && !paused.contains(services), "{paused}");
    for arguments in [&["plan", "--prune=delete"][..], &["apply", "--yes", "--prune=delete"]] {
        let deleted = said(arguments);
        assert!(deleted.contains(pages) && deleted.contains(services), "{deleted}");
        assert!(!deleted.contains("no `monitors`"), "{deleted}");
    }
}

#[test]
fn options_go_before_those_in_the_file() {
    let files = Directory::with(
        "uppy.yaml",
        &format!(
            "{SHOP}options: {{prune: delete, max_prunes: 5, something_new: 1}}\nfuture_things: [{{key: a, b: 1}}]\n"
        ),
    );
    let server = Server::new(|_| reply(200, planned(json!([]), false)));
    let options = |arguments: &[&str]| {
        run(&mut uppy_at(&server, &files, arguments)).ends_with(0);
        server.requests().last().unwrap().body["options"].clone()
    };

    assert_eq!(
        options(&["plan"]),
        json!({"prune": "delete", "max_prunes": 5, "something_new": 1})
    );
    assert_eq!(
        options(&[
            "plan",
            "--prune",
            "--adopt",
            "--allow-empty",
            "monitors",
            "--allow-empty",
            "services"
        ]),
        json!({
            "prune": "pause", "max_prunes": 5, "something_new": 1, "allow_empty": ["monitors", "services"],
            "adopt": "unmanaged",
        })
    );
    assert_eq!(
        options(&["plan", "--prune=delete", "--adopt=any", "--max-prunes", "7"]),
        json!({"prune": "delete", "max_prunes": 7, "something_new": 1, "adopt": "any"})
    );
    assert_eq!(
        server.requests()[0].body["future_things"],
        json!([{"key": "a", "b": 1}])
    );
}

#[test]
fn apply_carries_out_the_plan_it_showed() {
    let files = Directory::with("uppy.yaml", SHOP);
    let server = server(changes());

    run(&mut uppy_at(&server, &files, &["apply", "--yes"]))
        .ends_with(0)
        .prints("Plan: 1 to create")
        .prints("Applied: 1 created, 1 updated");

    let requests = server.requests();
    assert_eq!(requests[0].body["options"]["expect"], Value::Null);
    assert_eq!(requests[1].body["options"]["expect"], "v1:abc");
}

#[test]
fn apply_without_a_terminal_needs_a_yes() {
    let files = Directory::with("uppy.yaml", SHOP);
    let server = server(changes());

    run(&mut uppy_at(&server, &files, &["apply"]))
        .ends_with(1)
        .says("uppy apply --yes");

    assert!(server.requests().is_empty());
}

#[test]
fn apply_does_nothing_when_there_is_nothing_to_do() {
    let files = Directory::with("uppy.yaml", SHOP);
    let server = Server::new(|_| reply(200, planned(json!([]), false)));

    run(&mut uppy_at(&server, &files, &["apply", "--yes", "--expect", "v1:old"]))
        .ends_with(0)
        .prints("Nothing to change: 997 unchanged.");

    assert_eq!(server.count("POST", "/apply"), 0);
}

#[test]
fn a_plan_nobody_expected_is_a_conflict() {
    let files = Directory::with("uppy.yaml", SHOP);
    let server = server(changes());

    run(&mut uppy_at(&server, &files, &["apply", "--yes", "--expect", "v1:old"]))
        .ends_with(3)
        .says("v1:abc");
    assert_eq!(server.count("POST", "/apply"), 0);

    run(&mut uppy_at(&server, &files, &["apply", "--yes", "--expect", "v1:abc"])).ends_with(0);
}

/// Answers the first requests to apply like this, and the rest with success.
fn failing_first(times: u32, fail: impl Fn() -> common::Reply + Send + Sync + 'static, changed_after: bool) -> Server {
    let count = AtomicU32::new(0);

    Server::new(move |request| {
        if request.path == "/api/v1/apply/preview" {
            return reply(200, planned(changes(), true));
        }
        if count.fetch_add(1, Ordering::SeqCst) < times {
            return fail();
        }
        reply(200, planned(json!([]), changed_after))
    })
}

fn in_progress() -> common::Reply {
    reply(
        409,
        json!({"message": "Another run is being applied.", "code": "apply_in_progress"}),
    )
    .header("Retry-After", "1")
}

#[test]
fn apply_waits_for_another_run() {
    let files = Directory::with("uppy.yaml", SHOP);
    let server = failing_first(2, in_progress, true);
    let began = Instant::now();

    run(&mut uppy_at(&server, &files, &["apply", "--yes"]))
        .ends_with(0)
        .says("waiting for it to finish");

    assert!(began.elapsed() >= Duration::from_secs(2));
    assert_eq!(server.count("POST", "/apply"), 3);
}

#[test]
fn apply_does_not_wait_for_ever() {
    let files = Directory::with("uppy.yaml", SHOP);
    let server = failing_first(u32::MAX, in_progress, true);

    run(uppy_at(&server, &files, &["apply", "--yes"]).env("UPPY_TEST_PATIENCE_MS", "1500"))
        .ends_with(3)
        .says("Another run is being applied.");
}

#[test]
fn apply_goes_on_after_a_lost_answer() {
    let files = Directory::with("uppy.yaml", SHOP);
    let server = failing_first(1, lost, false);

    run(&mut uppy_at(&server, &files, &["apply", "--yes"]))
        .ends_with(0)
        .says("An earlier attempt had already carried it out.");

    let applied: Vec<_> = server
        .requests()
        .into_iter()
        .skip(1)
        .map(|request| request.body)
        .collect();
    assert_eq!(applied.len(), 2);
    assert_eq!(applied[0], applied[1]);

    let gone = failing_first(u32::MAX, lost, false);
    run(&mut uppy_at(&gone, &files, &["apply", "--yes"])).ends_with(4);
    assert_eq!(gone.count("POST", "/apply"), 4);
}

#[test]
fn other_conflicts_are_not_tried_again() {
    let files = Directory::with("uppy.yaml", SHOP);
    let refuse = || {
        reply(
            409,
            json!({"message": "The plan changed.", "code": "plan_changed", "fingerprint": "v1:new"}),
        )
    };
    let server = failing_first(u32::MAX, refuse, true);

    run(&mut uppy_at(&server, &files, &["apply", "--yes"]))
        .ends_with(3)
        .says("Look at `uppy plan` again");
    assert_eq!(server.count("POST", "/apply"), 1);
}

#[test]
fn errors_say_where_in_the_files_they_are() {
    let files = Directory::with("uppy/a.yaml", SHOP);
    files.write(
        "uppy/b.yaml",
        "monitors:\n  - key: blog\n    name: Blog\n    probe:\n      type: http\n      url: nonsense\n",
    );
    files.write("uppy/c.yaml", "defaults:\n  monitors:\n    interval_seconds: 1\n");
    let answer = json!({
        "message": "The document has 4 problems.",
        "code": "invalid_document",
        "errors": [
            {"path": "monitors[1].probe.url", "kind": "monitor", "key": "blog", "message": "Must be a URL."},
            {"path": "monitors[0].interval_seconds", "message": "Must be at least 20."},
            {"path": "managed_by.scope", "message": "Is too long."},
            {"path": "", "message": "Something else."},
        ],
    });
    let body = answer.clone();
    let server = Server::new(move |_| reply(422, body.clone()));

    run(&mut uppy_at(&server, &files, &["plan", "-f", "uppy"]))
        .ends_with(1)
        .says("The document has 4 problems. (status 422)")
        .says("  uppy/b.yaml:6: monitors \"blog\", probe.url: Must be a URL.")
        .says("  uppy/c.yaml:3: monitors \"shop\", interval_seconds: Must be at least 20.")
        .says("  uppy/a.yaml:2: managed_by.scope: Is too long.")
        .says("\n  Something else.");

    let ran = run(&mut uppy_at(
        &server,
        &files,
        &["plan", "-f", "uppy", "--output", "json"],
    ));
    assert_eq!(ran.ends_with(1).json(), answer);
}

#[test]
fn advice_comes_with_a_refusal() {
    let files = Directory::with("uppy.yaml", SHOP);
    let server = Server::new(|_| {
        reply(
            409,
            json!({"message": "Not yours.", "code": "owned_by_other", "errors": [
                {"path": "monitors[0]", "key": "shop", "message": "Made in the app."},
            ]}),
        )
    });

    run(&mut uppy_at(&server, &files, &["plan"]))
        .ends_with(3)
        .says("uppy.yaml:4: monitors \"shop\": Made in the app.")
        .says("--adopt");
}

const WITH_SECRETS: &str = "\
version: 1
scope: production
monitors:
  - key: shop
    name: Shop
    probe:
      type: http
      url: https://shop.example.com
      auth: {type: bearer, token: \"${env:TOKEN}\"}
notification_channels:
  - {key: chat, name: Chat, kind: slack, webhook_url: \"https://hooks.example.com/${env:HOOK}\"}
";

#[test]
fn secrets_are_sent_and_never_shown() {
    let files = Directory::with("uppy.yaml", WITH_SECRETS);
    // Tries to add a field, and holds a quote, which JSON writes differently.
    let token = "tok\"en-1234\", admin: true";
    let server = Server::new(|request| {
        let token = &request.body["monitors"][0]["probe"]["auth"]["token"];
        let hook = &request.body["notification_channels"][0]["webhook_url"];
        // A server that does everything wrong.
        let mut answer = planned(
            json!([{"kind": "monitor", "key": "shop", "name": token, "action": "update",
                    "changes": [{"field": "x", "from": [token], "to": {"a": hook}}]}]),
            true,
        );
        answer["warnings"] = json!([{"code": "x", "message": format!("Careful with {token} and {hook}.")}]);
        match request.path.as_str() {
            "/api/v1/apply/preview" => reply(200, answer),
            _ => reply(
                422,
                json!({"message": format!("Wrong: {}", token.as_str().unwrap()), "code": "x", "errors": [
                    {"path": "monitors[0].probe.auth.token", "message": token},
                ]}),
            ),
        }
    });

    for arguments in [
        &["plan"][..],
        &["plan", "--output", "json"],
        &["apply", "--yes"],
        &["apply", "--yes", "--output", "json"],
    ] {
        let ran = run(uppy_at(&server, &files, arguments)
            .env("TOKEN", token)
            .env("HOOK", "hook-5678"));
        ran.hides(token);
        ran.hides("en-1234");
        ran.hides("hook-5678");
        assert!(ran.stdout.contains("***"));
    }

    let body = &server.requests()[0].body;
    assert_eq!(
        body["monitors"][0]["probe"]["auth"],
        json!({"type": "bearer", "token": token})
    );
    assert_eq!(
        body["notification_channels"][0]["webhook_url"],
        "https://hooks.example.com/hook-5678"
    );
}

#[test]
fn a_plan_can_do_without_a_secret_but_apply_cannot() {
    let files = Directory::with("uppy.yaml", WITH_SECRETS);
    let server = Server::new(|_| reply(200, planned(json!([]), false)));

    run(uppy_at(&server, &files, &["plan"]).env("HOOK", ""))
        .ends_with(0)
        .says("warning: uppy.yaml:9: TOKEN is not set or empty")
        .says("warning: uppy.yaml:11: HOOK is not set or empty");
    let body = &server.requests()[0].body;
    assert_eq!(
        body["monitors"][0]["probe"]["auth"]["token"],
        json!({"$secret": "unknown"})
    );
    assert_eq!(
        body["notification_channels"][0]["webhook_url"],
        json!({"$secret": "unknown"})
    );

    run(uppy_at(&server, &files, &["apply", "--yes"]).env("HOOK", "hook"))
        .ends_with(1)
        .says("uppy.yaml:9: TOKEN is not set or empty");
    assert_eq!(server.requests().len(), 1);
}

#[test]
fn secrets_that_were_not_compared_are_mentioned() {
    let files = Directory::with("uppy.yaml", SHOP);
    let items = json!([{"kind": "monitor", "key": "shop", "action": "unchanged", "secrets_not_compared": ["probe.auth.token"]}]);
    let server = Server::new(move |request| match request.path.as_str() {
        "/api/v1/apply/preview" => reply(200, planned(items.clone(), false)),
        _ => reply(403, json!({"message": "This API key may only read."})),
    });

    run(&mut uppy_at(&server, &files, &["plan"]))
        .ends_with(0)
        .prints("The secrets of 1 were not compared");
    // Nothing to do as far as this key can see, but the other key may see more.
    run(&mut uppy_at(&server, &files, &["apply", "--yes"]))
        .ends_with(1)
        .says("may only read");
}
