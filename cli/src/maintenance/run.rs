//! `uppy maintenance run`: maintenance for as long as a command takes. The command always comes first: uppy passes on
//! its exit code, and trouble with the server does not stop it.

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::io::ErrorKind;
use std::process::{Child, Command, ExitStatus};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread::{self, sleep};
use std::time::{Duration, Instant};

use crate::args::{Connection, RunArgs, duration};
use crate::console;
use crate::failure::{Failure, NOT_EXECUTABLE, NOT_FOUND, Outcome, RUN_FAILED};

use super::keeper::{Keeper, Progress, Start};
use super::signals::{self, Signal};
use super::{Work, timeout};

const DEFAULT_MAX: u32 = 60;
/// How long somebody who pressed Ctrl+C has to wait for uppy at most.
const HURRIED: Duration = Duration::from_secs(3);
const PATIENT: Duration = Duration::from_secs(30);

pub enum Event {
    Signal(Signal),
    /// The command may have ended.
    ChildChanged,
    Started(Start),
    Finished,
}

pub fn run(args: RunArgs, connection: &Connection) -> Outcome {
    let max = args.max.unwrap_or(DEFAULT_MAX.max(args.minutes));
    if max < args.minutes {
        return Err(Failure::new(
            RUN_FAILED,
            format!(
                "--max {} is shorter than --for {}",
                duration(max),
                duration(args.minutes)
            ),
        ));
    }

    let key = args.key.unwrap_or_else(new_key);
    let work = Arc::new(Work::new(connection, key, &args.covers, &args.described)?);
    let progress = Arc::new(Progress::default());
    let (sender, events) = channel();
    signals::listen(sender.clone()).map_err(|error| format!("cannot listen for signals: {error}"))?;

    let (stop, stopped) = channel();
    let keeper = Keeper {
        work: Arc::clone(&work),
        progress: Arc::clone(&progress),
        minutes: args.minutes,
        max,
    };
    let to_run = sender.clone();
    thread::spawn(move || keeper.keep(&to_run, &stopped));

    let finish = Finish {
        work,
        progress,
        minutes: args.minutes,
    };
    let outcome = match wait_for_start(&events, &finish.work, args.required) {
        Ok(()) => supervise(&args.command, &events),
        Err(early) => Err(early),
    };
    drop(stop);

    match outcome {
        Ok(ended) => {
            finish.finish(&sender, &events, ended.was_signalled);
            Ok(ended.code)
        }
        Err(Early::Signalled(code)) => {
            finish.finish(&sender, &events, true);
            Ok(code)
        }
        Err(Early::Failed(failure)) => {
            if finish.may_have_started() {
                finish.finish(&sender, &events, false);
            }
            // Printed here, as `main` cannot tell the codes for the command from those of uppy.
            console::error(&failure.message);
            Ok(failure.code)
        }
    }
}

struct Ended {
    code: i32,
    was_signalled: bool,
}

/// Why there is no exit code of the command.
enum Early {
    Signalled(i32),
    Failed(Failure),
}

fn wait_for_start(events: &Receiver<Event>, work: &Work, is_required: bool) -> Result<(), Early> {
    loop {
        match events.recv() {
            Ok(Event::Signal(signal)) if signals::ends_uppy(signal) => {
                return Err(Early::Signalled(128 + signal.number));
            }
            Ok(Event::Started(Start::Done)) => return Ok(()),
            Ok(Event::Started(Start::Refused(fault))) => {
                return Err(not_run(&work.explain(fault).message));
            }
            Ok(Event::Started(Start::Unreachable(fault))) if is_required => return Err(not_run(&fault.to_string())),
            Ok(Event::Started(Start::Unreachable(fault))) => {
                console::warn(&format!(
                    "maintenance did not start: {fault}. The command runs anyway, and uppy keeps trying"
                ));
                return Ok(());
            }
            Ok(_) => {}
            Err(_) => return Err(Early::Failed(Failure::new(RUN_FAILED, "uppy stopped working"))),
        }
    }
}

fn not_run(why: &str) -> Early {
    let message = format!("maintenance did not start, so the command was not run: {why}");

    Early::Failed(Failure::new(RUN_FAILED, message))
}

fn supervise(command: &[std::ffi::OsString], events: &Receiver<Event>) -> Result<Ended, Early> {
    // Ctrl+C from before there was a command to send it to.
    while let Ok(event) = events.try_recv() {
        if let Event::Signal(signal) = event
            && signals::ends_uppy(signal)
        {
            return Err(Early::Signalled(128 + signal.number));
        }
    }

    let mut child = spawn(command)?;
    let mut was_signalled = false;

    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                return Ok(Ended {
                    code: code_of(status),
                    was_signalled,
                });
            }
            Ok(None) => {}
            Err(error) => {
                let message = format!("lost track of the command: {error}");
                return Err(Early::Failed(Failure::new(RUN_FAILED, message)));
            }
        }

        // Looks again now and then, in case the news about the child got lost.
        if let Ok(Event::Signal(signal)) = events.recv_timeout(Duration::from_secs(1)) {
            was_signalled |= signals::ends_uppy(signal);
            pass_on(&child, signal);
        }
    }
}

fn pass_on(child: &Child, signal: Signal) {
    if !signal.is_from_terminal {
        signals::forward(child.id(), signal);
    }
}

fn spawn(command: &[std::ffi::OsString]) -> Result<Child, Early> {
    let [program, arguments @ ..] = command else {
        return Err(Early::Failed(Failure::new(RUN_FAILED, "there is no command to run")));
    };

    Command::new(program).args(arguments).spawn().map_err(|error| {
        let code = match error.kind() {
            ErrorKind::NotFound => NOT_FOUND,
            _ => NOT_EXECUTABLE,
        };
        let message = format!("cannot run {}: {error}", program.to_string_lossy());

        Early::Failed(Failure::new(code, message))
    })
}

fn code_of(status: ExitStatus) -> i32 {
    #[cfg(unix)]
    if let Some(signal) = std::os::unix::process::ExitStatusExt::signal(&status) {
        return 128 + signal;
    }

    status.code().unwrap_or(RUN_FAILED)
}

struct Finish {
    work: Arc<Work>,
    progress: Arc<Progress>,
    minutes: u32,
}

impl Finish {
    fn may_have_started(&self) -> bool {
        let progress = &self.progress;

        progress.has_started.load(Ordering::SeqCst)
            || progress.is_unsettled.load(Ordering::SeqCst)
            || progress.is_starting.load(Ordering::SeqCst)
    }

    /// Ends maintenance, for as long as it is worth waiting for. After a signal that is not long, and one more skips it.
    fn finish(self, sender: &Sender<Event>, events: &Receiver<Event>, was_signalled: bool) {
        if self.progress.is_of_others.load(Ordering::SeqCst) {
            return;
        }

        let is_hurried = Arc::new(AtomicBool::new(was_signalled));
        let mut deadline = Instant::now() + if was_signalled { HURRIED } else { PATIENT };
        let left_behind = format!(
            "maintenance {} may still be on. It ends by itself within {}, or with: uppy maintenance finish --key {}",
            self.work.key,
            duration(self.minutes),
            self.work.key
        );
        let to_finish = sender.clone();
        let hurry = Arc::clone(&is_hurried);
        thread::spawn(move || {
            self.request(&hurry);
            let _ = to_finish.send(Event::Finished);
        });

        loop {
            match events.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                Ok(Event::Finished) => return,
                Ok(Event::Signal(signal)) if signals::ends_uppy(signal) => {
                    if is_hurried.swap(true, Ordering::SeqCst) {
                        console::warn(&left_behind);
                        return;
                    }
                    deadline = Instant::now() + HURRIED;
                }
                Ok(_) => {}
                Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => {
                    console::warn(&left_behind);
                    return;
                }
            }
        }
    }

    fn request(&self, hurry: &AtomicBool) {
        self.wait_for_the_start(hurry);

        for attempt in 1.. {
            let is_unsettled = self.progress.is_unsettled.load(Ordering::SeqCst);
            let has_started = self.progress.has_started.load(Ordering::SeqCst);

            let fault = match self.work.finish(timeout()) {
                Ok(_) => {
                    if has_started || is_unsettled {
                        console::note(&format!("uppy: maintenance {} is finished.", self.work.key));
                    }
                    return;
                }
                Err(fault) => fault,
            };

            match fault.status() {
                // A start without an answer may still be on its way in the server.
                Some(404) if is_unsettled && attempt < 3 => sleep(Duration::from_millis(700)),
                Some(404) if !has_started => return,
                _ if fault.is_temporary() && has_started | is_unsettled && attempt < 5 => {
                    let pause = Duration::from_secs(1) * attempt;
                    sleep(if hurry.load(Ordering::SeqCst) {
                        Duration::from_millis(500)
                    } else {
                        pause
                    });
                }
                _ => {
                    if has_started || is_unsettled {
                        console::warn(&format!(
                            "maintenance {} could not be finished: {fault}. It ends by itself within {}",
                            self.work.key,
                            duration(self.minutes)
                        ));
                    }
                    return;
                }
            }
        }
    }

    /// Finishing before a start that is still on its way would leave that maintenance behind.
    fn wait_for_the_start(&self, hurry: &AtomicBool) {
        let began = Instant::now();

        while self.progress.is_starting.load(Ordering::SeqCst) {
            let patience = if hurry.load(Ordering::SeqCst) {
                HURRIED / 3
            } else {
                timeout()
            };
            if began.elapsed() >= patience {
                return;
            }
            sleep(Duration::from_millis(20));
        }
    }
}

/// A key nobody else has. Two deploys at the same moment need one each, or the first to finish ends both.
fn new_key() -> String {
    let random = || RandomState::new().build_hasher().finish();

    format!(
        "uppy-run-{:016x}",
        random() ^ random().rotate_left(32) ^ u64::from(std::process::id())
    )
}
