//! `uppy maintenance`, against a server that keeps one window. A minute takes a tenth of a second here.
#![cfg(unix)]

mod common;

use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::sleep;
use std::time::{Duration, Instant};

use common::{Directory, Ran, Reply, Request, Server, reply, run, uppy, uppy_at, wait_until};
use serde_json::{Value, json};

const MINUTE: Duration = Duration::from_millis(100);

/// What the server does instead of its work.
#[derive(Clone, Copy, PartialEq)]
enum Mood {
    Fine,
    /// Does the work and answers too late.
    Slow,
    Broken,
    Refuses(u16),
}

struct Window {
    ends_at: Option<Instant>,
    mood: Mood,
}

struct Uptime {
    server: Server,
    window: Arc<Mutex<Window>>,
}

impl Uptime {
    fn new() -> Self {
        let window = Arc::new(Mutex::new(Window {
            ends_at: None,
            mood: Mood::Fine,
        }));
        let known = Arc::clone(&window);

        Self {
            server: Server::new(move |request| known.lock().unwrap().answer(request)),
            window,
        }
    }

    fn with(mood: Mood) -> Self {
        let uptime = Self::new();
        uptime.set(mood);

        uptime
    }

    fn set(&self, mood: Mood) {
        self.window.lock().unwrap().mood = mood;
    }

    fn is_active(&self) -> bool {
        self.window.lock().unwrap().is_active()
    }

    fn end(&self) {
        self.window.lock().unwrap().ends_at = Some(Instant::now());
    }

    fn starts(&self) -> usize {
        self.server
            .requests()
            .iter()
            .filter(|request| request.method == "PUT")
            .count()
    }

    fn renewals(&self) -> usize {
        self.server.count("POST", "/renewal")
    }

    fn completions(&self) -> usize {
        self.server.count("POST", "/completion")
    }
}

impl Window {
    fn is_active(&self) -> bool {
        self.ends_at.is_some_and(|end| end > Instant::now())
    }

    fn answer(&mut self, request: &Request) -> Reply {
        let minutes = |field: &str| MINUTE * u32::try_from(request.body[field].as_u64().unwrap()).unwrap();
        let shown = |is_active: bool| json!({"key": "deploy", "active": is_active, "monitor_count": 3, "ends_at": "2026-01-31T10:00:00Z"});

        match self.mood {
            Mood::Refuses(status) => {
                return reply(
                    status,
                    json!({"message": "Refused.", "errors": {"selector.tags": ["Unknown tag."]}}),
                );
            }
            Mood::Broken => return reply(500, json!({"message": "Server Error"})),
            Mood::Fine | Mood::Slow => {}
        }
        let answer = if request.method == "PUT" {
            self.ends_at = self.ends_at.max(Some(Instant::now() + minutes("duration_minutes")));
            reply(200, shown(true))
        } else if self.ends_at.is_none() {
            reply(404, json!({"message": "Not Found"}))
        } else if request.path.ends_with("/renewal") {
            if !self.is_active() {
                return reply(409, json!({"message": "The maintenance window is not in progress."}));
            }
            self.ends_at = self.ends_at.max(Some(Instant::now() + minutes("minutes")));
            reply(200, shown(true))
        } else {
            if self.is_active() {
                self.ends_at = Some(Instant::now());
            }
            reply(200, shown(false))
        };

        match self.mood {
            Mood::Slow => answer.after(Duration::from_secs(5)),
            _ => answer,
        }
    }
}

/// `uppy maintenance run --tag shop <options> -- sh -c <script>`
fn around(uptime: &Uptime, files: &Directory, options: &[&str], script: &str) -> Command {
    let mut arguments = vec!["maintenance", "run", "--tag", "shop"];
    arguments.extend(options);
    arguments.extend(["--", "sh", "-c", script]);
    let mut command = uppy_at(&uptime.server, files, &arguments);
    command.env("UPPY_TEST_MINUTE_MS", MINUTE.as_millis().to_string());

    command
}

fn begin(command: &mut Command) -> Child {
    command.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap()
}

fn end(child: Child) -> Ran {
    Ran::of(&child.wait_with_output().unwrap())
}

#[test]
fn a_command_runs_during_maintenance() {
    let (uptime, files) = (Uptime::new(), Directory::new());

    let ran = run(&mut around(
        &uptime,
        &files,
        &[
            "--key",
            "deploy",
            "--group",
            "Acme",
            "--monitor",
            "shop.web",
            "--title",
            "New version",
        ],
        "echo out; echo err >&2; exit 7",
    ));

    ran.ends_with(7).says("err").says("maintenance deploy is finished");
    assert_eq!(ran.stdout, "out\n");
    let requests = uptime.server.requests();
    assert!(requests[0].is("PUT", "/api/v1/maintenance-windows/by-key/deploy"));
    assert_eq!(
        requests[0].body,
        json!({
            "title": "New version", "duration_minutes": 10, "monitor_keys": ["shop.web"],
            "selector": {"tags": ["shop"], "groups": ["Acme"]},
        })
    );
    assert!(requests[1].is("POST", "/api/v1/maintenance-windows/by-key/deploy/completion"));
    assert!(!uptime.is_active());
}

#[test]
fn each_run_has_a_key_of_its_own() {
    let (uptime, files) = (Uptime::new(), Directory::new());

    for _ in 0..2 {
        run(&mut around(&uptime, &files, &[], "true")).ends_with(0);
    }

    let requests = uptime.server.requests();
    assert!(requests[0].path.contains("/by-key/uppy-run-"));
    assert_ne!(requests[0].path, requests[2].path);
}

#[test]
fn a_long_command_has_its_maintenance_renewed() {
    let (uptime, files) = (Uptime::new(), Directory::new());

    // 25 minutes, of which the first renewal comes after 5.
    let child = begin(&mut around(&uptime, &files, &["--for", "10m"], "sleep 2.5"));
    wait_until("it started", || uptime.is_active());
    let began = Instant::now();
    while began.elapsed() < Duration::from_millis(2200) {
        assert!(uptime.is_active());
        sleep(Duration::from_millis(20));
    }
    let ran = end(child);

    ran.ends_with(0);
    assert_eq!((uptime.starts(), uptime.completions()), (1, 1));
    assert!((3..=5).contains(&uptime.renewals()), "{}", uptime.renewals());
}

#[test]
fn renewing_stops_at_the_maximum() {
    let (uptime, files) = (Uptime::new(), Directory::new());

    let ran = run(&mut around(
        &uptime,
        &files,
        &["--for", "10m", "--max", "15m"],
        "sleep 2.2",
    ));

    ran.ends_with(0)
        .says("the command has been running for 15m, the longest that --max allows");
    assert_eq!(uptime.renewals(), 1);
    assert_eq!(uptime.starts(), 1);
    assert_eq!(uptime.completions(), 1);
}

#[test]
fn a_mistake_keeps_the_command_from_running() {
    for status in [401, 403, 404, 409, 422] {
        let (uptime, files) = (Uptime::with(Mood::Refuses(status)), Directory::new());

        run(&mut around(&uptime, &files, &[], "touch ran"))
            .ends_with(125)
            .says("so the command was not run: Refused.")
            .says("Unknown tag.");

        assert!(!files.path().join("ran").exists());
        assert_eq!((uptime.starts(), uptime.completions()), (1, 0));
    }
}

#[test]
fn wrong_usage_of_run_ends_with_125() {
    let files = Directory::new();

    run(&mut uppy(&files, &["maintenance", "run", "--", "true"])).ends_with(125);
    run(&mut uppy(&files, &["maintenance", "run", "--tag", "a"])).ends_with(125);
    run(&mut uppy(&files, &["maintenance", "run", "--tag", "a", "--", "true"]))
        .ends_with(125)
        .says("UPPYBASE_URL");
    let (uptime, files) = (Uptime::new(), Directory::new());
    run(&mut around(&uptime, &files, &["--for", "2h", "--max", "1h"], "true")).ends_with(125);
    run(&mut uppy(&files, &["maintenance", "finish"])).ends_with(1);
}

#[test]
fn a_command_that_cannot_run_leaves_no_maintenance_behind() {
    let (uptime, files) = (Uptime::new(), Directory::with("no-program", "text"));
    let program = |name: &str| {
        run(&mut uppy_at(
            &uptime.server,
            &files,
            &["maintenance", "run", "--tag", "shop", "--key", "deploy", "--", name],
        ))
    };

    program("no-such-program").ends_with(127);
    assert!(!uptime.is_active());
    program("./no-program").ends_with(126);
    assert!(!uptime.is_active());
    assert_eq!(uptime.completions(), 2);
}

#[test]
fn the_command_runs_without_the_server() {
    let (uptime, files) = (Uptime::new(), Directory::new());
    uptime.server.go_away();

    run(&mut around(&uptime, &files, &[], "echo ran; exit 3"))
        .ends_with(3)
        .prints("ran")
        .says("The command runs anyway");
}

#[test]
fn a_server_that_comes_back_still_gets_the_maintenance() {
    let (uptime, files) = (Uptime::new(), Directory::new());
    uptime.server.go_away();

    let child = begin(&mut around(
        &uptime,
        &files,
        &[],
        "touch ran; while [ ! -e done ]; do sleep 0.05; done",
    ));
    wait_until("the command runs", || files.path().join("ran").exists());
    uptime.server.come_back();
    wait_until("it started after all", || uptime.is_active());
    files.write("done", "");
    let ran = end(child);

    ran.ends_with(0).says("is on.").says("is finished.");
    assert!(!uptime.is_active());
}

#[test]
fn required_maintenance_stops_the_command() {
    let (uptime, files) = (Uptime::with(Mood::Broken), Directory::new());

    run(&mut around(&uptime, &files, &["--required"], "touch ran")).ends_with(125);

    assert!(!files.path().join("ran").exists());
    assert_eq!(uptime.starts(), 3);
}

#[test]
fn a_start_without_an_answer_is_finished_too() {
    let (uptime, files) = (Uptime::with(Mood::Slow), Directory::new());

    let mut command = around(
        &uptime,
        &files,
        &["--key", "deploy", "--for", "10h"],
        "touch ran; while [ ! -e done ]; do sleep 0.05; done",
    );
    let child = begin(command.env("UPPY_TEST_TIMEOUT_MS", "200"));
    wait_until("the command runs", || files.path().join("ran").exists());
    assert!(uptime.is_active());
    uptime.set(Mood::Fine);
    files.write("done", "");

    end(child).ends_with(0).says("maintenance did not start");
    assert!(!uptime.is_active());
    assert!(
        uptime
            .server
            .requests()
            .iter()
            .all(|request| request.path.contains("/deploy"))
    );
}

#[test]
fn a_start_that_is_still_on_its_way_is_waited_for() {
    let (uptime, files) = (Uptime::new(), Directory::new());
    uptime.server.go_away();
    let child = begin(&mut around(
        &uptime,
        &files,
        &["--for", "10h"],
        "touch ran; while [ ! -e done ]; do sleep 0.05; done",
    ));
    wait_until("the command runs", || files.path().join("ran").exists());

    // Answers the start after five seconds, while the command is long done.
    uptime.set(Mood::Slow);
    uptime.server.come_back();
    wait_until("the start arrives", || uptime.starts() == 1);
    uptime.set(Mood::Fine);
    files.write("done", "");

    end(child).ends_with(0);
    assert!(!uptime.is_active());
    let last = uptime.server.requests().pop().unwrap();
    assert!(last.path.ends_with("/completion"));
}

#[test]
fn a_server_that_is_away_for_a_while_is_asked_until_it_is_back() {
    let (uptime, files) = (Uptime::new(), Directory::new());
    let child = begin(&mut around(
        &uptime,
        &files,
        &["--key", "deploy"],
        "while [ ! -e done ]; do sleep 0.05; done",
    ));
    wait_until("it started", || uptime.is_active());

    uptime.server.go_away();
    wait_until("it ran out", || !uptime.is_active());
    uptime.server.come_back();
    wait_until("it goes on with the same key", || uptime.is_active());
    files.write("done", "");
    let ran = end(child);

    ran.ends_with(0)
        .says("could not be renewed")
        .says("Uppy keeps trying")
        .says("maintenance deploy is on.");
    assert_eq!(ran.stderr.matches("could not be renewed").count(), 1);
    assert_eq!(uptime.starts(), 2);
    assert!(!uptime.is_active());
}

#[test]
fn maintenance_that_somebody_finished_stays_finished() {
    let (uptime, files) = (Uptime::new(), Directory::new());
    let child = begin(&mut around(&uptime, &files, &["--key", "deploy"], "sleep 2"));
    wait_until("it started", || uptime.is_active());

    uptime.end();
    let ran = end(child);

    ran.ends_with(0).says("somebody finished maintenance deploy");
    assert_eq!((uptime.starts(), uptime.renewals()), (1, 1));
}

#[test]
fn a_server_that_is_away_at_the_end_does_not_change_the_exit_code() {
    let (uptime, files) = (Uptime::new(), Directory::new());
    let child = begin(&mut around(
        &uptime,
        &files,
        &["--key", "deploy", "--for", "10h"],
        "while [ ! -e done ]; do sleep 0.05; done; exit 5",
    ));
    wait_until("it started", || uptime.is_active());

    uptime.set(Mood::Broken);
    files.write("done", "");

    end(child)
        .ends_with(5)
        .says("maintenance deploy could not be finished")
        .says("It ends by itself within 10h");
    assert!(uptime.completions() > 1);
}

#[test]
fn the_separate_steps_print_the_window() {
    let (uptime, files) = (Uptime::new(), Directory::new());
    let step = |arguments: &[&str]| run(&mut uppy_at(&uptime.server, &files, arguments));

    step(&["maintenance", "renew", "--key", "deploy", "--for", "5m"]).ends_with(1);
    step(&[
        "maintenance",
        "start",
        "--key",
        "deploy",
        "--for",
        "10h",
        "--service",
        "shop",
    ])
    .ends_with(0)
    .prints("Maintenance deploy covers 3 monitors until 2026-01-31T10:00:00Z.");
    let renewed = step(&["maintenance", "renew", "--key", "deploy", "--for", "5m", "-o", "json"]);
    assert_eq!(renewed.ends_with(0).json()["active"], true);
    step(&["maintenance", "finish", "--key", "deploy"])
        .ends_with(0)
        .prints("is over");
    step(&["maintenance", "renew", "--key", "deploy", "--for", "5m"])
        .ends_with(3)
        .says("not in progress");
    uptime.server.go_away();
    step(&["maintenance", "finish", "--key", "deploy"]).ends_with(4);

    let bodies: Vec<Value> = uptime
        .server
        .requests()
        .into_iter()
        .map(|request| request.body)
        .collect();
    assert_eq!(bodies[1]["selector"], json!({"services": ["shop"]}));
    assert_eq!(bodies[2], json!({"minutes": 5}));
}

mod signals {
    use super::*;

    use std::fs::File;
    use std::io::{Read, Write};
    use std::os::fd::FromRawFd;
    use std::os::unix::process::CommandExt;

    fn signal(child: &Child, signal: i32) {
        let pid = libc::pid_t::try_from(child.id()).unwrap();
        // SAFETY: takes two numbers and touches no memory.
        assert_eq!(unsafe { libc::kill(pid, signal) }, 0);
    }

    /// So that nothing depends on whether the tests themselves run in one.
    fn without_terminal(command: &mut Command) -> &mut Command {
        // SAFETY: setsid() may be called between fork and exec.
        unsafe {
            command.pre_exec(|| match libc::setsid() {
                -1 => Err(std::io::Error::last_os_error()),
                _ => Ok(()),
            })
        }
    }

    /// Counts a signal and stops at the first, a little later.
    fn counting(signal: &str) -> String {
        format!(
            "trap 'echo {signal} >> seen' {signal}; touch ready; while [ ! -s seen ]; do sleep 0.05; done; sleep 0.3; exit 9"
        )
    }

    fn ready(files: &Directory) {
        wait_until("the command is ready", || files.path().join("ready").exists());
    }

    #[test]
    fn a_signal_to_uppy_reaches_the_command() {
        for (name, number) in [("TERM", libc::SIGTERM), ("INT", libc::SIGINT), ("USR1", libc::SIGUSR1)] {
            let (uptime, files) = (Uptime::new(), Directory::new());
            let child = begin(without_terminal(&mut around(
                &uptime,
                &files,
                &["--for", "10h"],
                &counting(name),
            )));
            ready(&files);

            signal(&child, number);

            end(child).ends_with(9);
            assert_eq!(files.read("seen"), format!("{name}\n"));
            assert!(!uptime.is_active());
        }
    }

    #[test]
    fn a_command_that_a_signal_ended_gives_128_and_the_signal() {
        let (uptime, files) = (Uptime::new(), Directory::new());

        run(&mut around(&uptime, &files, &[], "kill -KILL $$")).ends_with(137);
        let child = begin(&mut around(
            &uptime,
            &files,
            &["--for", "10h"],
            "touch ready; exec sleep 30",
        ));
        ready(&files);
        signal(&child, libc::SIGTERM);
        end(child).ends_with(143);

        assert!(!uptime.is_active());
    }

    #[test]
    fn a_signal_before_the_command_runs_keeps_it_from_running() {
        let (uptime, files) = (Uptime::with(Mood::Slow), Directory::new());
        let child = begin(&mut around(&uptime, &files, &["--for", "10h"], "touch ran"));
        wait_until("the start arrives", || uptime.starts() == 1);
        uptime.set(Mood::Fine);
        let began = Instant::now();

        signal(&child, libc::SIGTERM);

        end(child).ends_with(143);
        assert!(began.elapsed() < Duration::from_millis(3500));
        assert!(!files.path().join("ran").exists());
        assert!(!uptime.is_active());
    }

    #[test]
    fn finishing_after_a_signal_is_short_and_another_one_skips_it() {
        for skips in [false, true] {
            let (uptime, files) = (Uptime::new(), Directory::new());
            let child = begin(without_terminal(&mut around(
                &uptime,
                &files,
                &["--key", "deploy", "--for", "10h"],
                "touch ready; exec sleep 30",
            )));
            ready(&files);
            uptime.set(Mood::Slow);
            let began = Instant::now();

            signal(&child, libc::SIGINT);
            wait_until("it is being finished", || uptime.completions() == 1);
            if skips {
                signal(&child, libc::SIGINT);
            }

            end(child)
                .ends_with(130)
                .says("maintenance deploy may still be on")
                .says("uppy maintenance finish --key deploy");
            let (least, most) = if skips { (0, 1500) } else { (2500, 4000) };
            let took = began.elapsed().as_millis();
            assert!((least..most).contains(&took), "{took}");
        }
    }

    #[test]
    fn maintenance_of_an_uppy_that_was_killed_runs_out() {
        let (uptime, files) = (Uptime::new(), Directory::new());
        let mut command = around(&uptime, &files, &["--for", "10m"], "touch ready; exec sleep 3");
        let mut child = command.stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
        ready(&files);
        assert!(uptime.is_active());

        child.kill().unwrap();
        child.wait().unwrap();
        let asked = uptime.server.requests().len();
        wait_until("it ran out", || !uptime.is_active());
        sleep(MINUTE * 10);

        assert_eq!(uptime.server.requests().len(), asked);
        assert_eq!(uptime.completions(), 0);
    }

    #[test]
    fn what_was_ignored_stays_ignored() {
        let (uptime, files) = (Uptime::new(), Directory::new());
        let mut command = around(
            &uptime,
            &files,
            &["--for", "10h"],
            "touch ready; kill -HUP $$; while [ ! -e done ]; do sleep 0.05; done",
        );
        // SAFETY: signal() may be called between fork and exec.
        unsafe {
            command.pre_exec(|| {
                libc::signal(libc::SIGHUP, libc::SIG_IGN);
                Ok(())
            });
        }
        let child = begin(&mut command);
        ready(&files);

        signal(&child, libc::SIGHUP);
        sleep(Duration::from_millis(300));
        files.write("done", "");

        end(child).ends_with(0);
    }

    /// Runs a command in a terminal of its own, types this once it is ready, and returns the exit code and what was seen.
    fn in_a_terminal(mut command: Command, typed: &[u8], mut is_ready: impl FnMut() -> bool) -> (Option<i32>, String) {
        let (mut ours, mut theirs) = (0, 0);
        // SAFETY: the pointers are to two numbers, and nulls ask for a terminal with the usual settings.
        let opened = unsafe {
            libc::openpty(
                &raw mut ours,
                &raw mut theirs,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        assert_eq!(opened, 0);
        // SAFETY: both were just opened and belong to nobody else, and what runs before exec only makes system calls.
        unsafe {
            let terminal = File::from_raw_fd(theirs);
            command
                .stdin(terminal.try_clone().unwrap())
                .stdout(terminal.try_clone().unwrap())
                .stderr(terminal)
                .pre_exec(|| {
                    // Its type differs between macOS and Linux...
                    #[allow(clippy::useless_conversion)]
                    let take_terminal = libc::TIOCSCTTY.into();

                    if libc::setsid() == -1 || libc::ioctl(0, take_terminal, 0) == -1 {
                        return Err(std::io::Error::last_os_error());
                    }
                    Ok(())
                });
        }
        let mut child = command.spawn().unwrap();
        // Holds the other end of the terminal, which would keep it open.
        drop(command);
        // SAFETY: just opened, and used nowhere else.
        let mut terminal = unsafe { File::from_raw_fd(ours) };
        let mut screen = terminal.try_clone().unwrap();
        let reader = std::thread::spawn(move || {
            let mut seen = Vec::new();
            // Linux says that the terminal is gone with an error.
            let _ = screen.read_to_end(&mut seen);
            String::from_utf8_lossy(&seen).into_owned()
        });

        wait_until("it is time to type", &mut is_ready);
        terminal.write_all(typed).unwrap();

        (child.wait().unwrap().code(), reader.join().unwrap())
    }

    #[test]
    fn ctrl_c_in_a_terminal_reaches_the_command_once() {
        let (uptime, files) = (Uptime::new(), Directory::new());
        // A shell takes two signals that come close together for one; this counts them all.
        let count = r#"exec perl -e '$SIG{INT} = sub { $n++ }; open F, ">ready"; select undef, undef, undef, .05 for 1..20; exit 10 + $n'"#;
        let command = around(&uptime, &files, &["--for", "10h"], count);

        let (code, _) = in_a_terminal(command, b"\x03", || files.path().join("ready").exists());

        assert_eq!(code, Some(11));
        assert!(!uptime.is_active());
    }

    #[test]
    fn apply_asks_on_a_terminal() {
        let files = Directory::with("uppy.yaml", common::SHOP);

        for (deletes, answer, code, applied) in [
            (false, "y\n", 0, 1),
            (false, "\n", 1, 0),
            (true, "y\n", 1, 0),
            (true, "1\n", 0, 1),
        ] {
            let action = if deletes { "delete" } else { "update" };
            let items = json!([{"kind": "monitor", "key": "old", "action": action}]);
            let server = Server::new(move |_| reply(200, common::planned(items.clone(), true)));
            let mut command = uppy_at(&server, &files, &["apply"]);
            command.env("NO_COLOR", "1").env("TERM", "xterm");

            let (ended_with, seen) = in_a_terminal(command, answer.as_bytes(), || true);

            assert_eq!(ended_with, Some(code), "{action} {answer:?}: {seen}");
            assert_eq!(server.count("POST", "/apply"), applied);
        }
    }

    #[test]
    fn color_is_for_terminals_that_want_it() {
        let files = Directory::with("uppy.yaml", common::SHOP);
        let items = json!([{"kind": "monitor", "key": "shop", "action": "create"}]);
        let server = Server::new(move |_| reply(200, common::planned(items.clone(), true)));

        for (variable, value, is_colored) in [
            ("TERM", "xterm", true),
            ("NO_COLOR", "1", false),
            ("TERM", "dumb", false),
        ] {
            let mut command = uppy_at(&server, &files, &["plan"]);
            command.env(variable, value);

            let (_, seen) = in_a_terminal(command, b"", || true);

            assert_eq!(seen.contains('\u{1b}'), is_colored, "{variable}={value}: {seen}");
        }
    }
}
