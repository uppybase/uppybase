//! Starts maintenance for `uppy maintenance run` and has it go on, in a thread of its own so that a slow server never
//! holds up the command.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime};

use crate::api::Fault;
use crate::args::{duration, minute};
use crate::console;

use super::run::Event;
use super::{ATTEMPTS, Work, pause_after, timeout};

/// What happened to the requests to start, for whoever has to finish.
#[derive(Default)]
pub struct Progress {
    pub has_started: AtomicBool,
    pub is_starting: AtomicBool,
    /// A request to start got no answer, so it may still have started or be about to.
    pub is_unsettled: AtomicBool,
    /// The key belongs to work of somebody else, which is not ours to finish.
    pub is_of_others: AtomicBool,
}

pub enum Start {
    Done,
    Refused(Fault),
    /// The keeper goes on trying.
    Unreachable(Fault),
}

pub struct Keeper {
    pub work: Arc<Work>,
    pub progress: Arc<Progress>,
    pub minutes: u32,
    pub max: u32,
}

enum Phase {
    NotStarted,
    /// Maintenance goes on until then at least.
    Until(Moment),
    /// Nothing left to do but let the command finish.
    Over,
}

impl Keeper {
    /// Until `stop` is closed.
    pub fn keep(self, events: &Sender<Event>, stop: &Receiver<()>) {
        let last = Moment::now().plus(minute() * self.max);
        let mut phase = match self.first_start() {
            Ok(end) => {
                let _ = events.send(Event::Started(Start::Done));
                Phase::Until(end)
            }
            Err(fault) if fault.is_temporary() => {
                let _ = events.send(Event::Started(Start::Unreachable(fault)));
                Phase::NotStarted
            }
            Err(fault) => {
                let _ = events.send(Event::Started(Start::Refused(fault)));
                return;
            }
        };
        let mut has_failed = false;

        loop {
            let wait = match &phase {
                Phase::NotStarted => self.retry_pause(),
                Phase::Until(_) if has_failed => self.retry_pause(),
                Phase::Until(end) if self.minutes_until(&last, end) == 0 => end.left(),
                Phase::Until(end) => end.left().saturating_sub(minute() * self.minutes / 2),
                Phase::Over => Duration::MAX,
            };
            if !is_quiet_for(stop, wait) {
                return;
            }

            let minutes = match &phase {
                Phase::Until(end) => self.minutes_until(&last, end),
                _ => self.minutes_left(&last),
            };
            if minutes == 0 {
                console::warn(&format!(
                    "the command has been running for {}, the longest that --max allows. Maintenance {} is over, and alerts are sent again",
                    duration(self.max),
                    self.work.key
                ));
                phase = Phase::Over;
                continue;
            }

            let result = match &phase {
                Phase::NotStarted => self.start(minutes),
                Phase::Until(end) => self.renew(minutes, end),
                Phase::Over => continue,
            };
            phase = match result {
                Ok(Some(end)) => {
                    if has_failed || matches!(phase, Phase::NotStarted) {
                        console::note(&format!("uppy: maintenance {} is on.", self.work.key));
                    }
                    has_failed = false;
                    Phase::Until(end)
                }
                Ok(None) => {
                    console::warn(&format!(
                        "somebody finished maintenance {} while the command is still running. It is not started again, and alerts are sent",
                        self.work.key
                    ));
                    Phase::Over
                }
                Err(fault) if matches!(phase, Phase::NotStarted) && !fault.is_temporary() => {
                    console::warn(&format!("maintenance {} cannot be started: {fault}", self.work.key));
                    Phase::Over
                }
                Err(fault) => {
                    if !has_failed && matches!(phase, Phase::Until(_)) {
                        console::warn(&format!(
                            "maintenance {} could not be renewed: {fault}. Uppy keeps trying",
                            self.work.key
                        ));
                    }
                    has_failed = true;
                    phase
                }
            };
        }
    }

    fn first_start(&self) -> Result<Moment, Fault> {
        let mut attempt = 1;

        loop {
            match self.start(self.minutes) {
                Ok(end) => return Ok(end.unwrap_or_else(Moment::now)),
                Err(fault) if fault.is_temporary() && attempt < ATTEMPTS => {
                    sleep(pause_after(attempt));
                    attempt += 1;
                }
                Err(fault) => return Err(fault),
            }
        }
    }

    fn start(&self, minutes: u32) -> Result<Option<Moment>, Fault> {
        let asked = Moment::now();
        let progress = &self.progress;
        progress.is_starting.store(true, Ordering::SeqCst);
        let answer = self.work.start(minutes, timeout());

        match &answer {
            Ok(_) => {
                progress.has_started.store(true, Ordering::SeqCst);
                progress.is_unsettled.store(false, Ordering::SeqCst);
            }
            Err(fault) if fault.is_unsettled() => progress.is_unsettled.store(true, Ordering::SeqCst),
            Err(fault) if fault.status() == Some(409) => progress.is_of_others.store(true, Ordering::SeqCst),
            Err(_) => {}
        }
        progress.is_starting.store(false, Ordering::SeqCst);

        // By the clock here, from before the request: the server ends it no earlier than this.
        answer.map(|_| Some(asked.plus(minute() * minutes)))
    }

    /// When it ends now, or `None` when somebody else finished it.
    fn renew(&self, minutes: u32, end: &Moment) -> Result<Option<Moment>, Fault> {
        let asked = Moment::now();

        match self.work.renew(minutes, timeout()) {
            Ok(_) => Ok(Some(asked.plus(minute() * minutes))),
            Err(fault) if matches!(fault.status(), Some(404 | 409)) => {
                if end.is_past() {
                    self.start(minutes)
                } else {
                    Ok(None)
                }
            }
            Err(fault) => Err(fault),
        }
    }

    /// For how many minutes to ask, so that maintenance lasts no longer than `last`.
    fn minutes_left(&self, last: &Moment) -> u32 {
        let left = last.left().as_secs_f64() / minute().as_secs_f64();

        // Rounded to the nearest one, as asking takes a moment too.
        (left.round() as u32).min(self.minutes)
    }

    /// The same, or 0 when that would add nothing to what there is.
    fn minutes_until(&self, last: &Moment, end: &Moment) -> u32 {
        let gain = last.left().saturating_sub(end.left());

        if gain < minute() / 2 {
            0
        } else {
            self.minutes_left(last)
        }
    }

    fn retry_pause(&self) -> Duration {
        (minute() * self.minutes / 10).min(Duration::from_secs(30))
    }
}

/// Whether the command was still running after this long.
fn is_quiet_for(stop: &Receiver<()>, wait: Duration) -> bool {
    if wait == Duration::MAX {
        let _ = stop.recv();
        return false;
    }

    stop.recv_timeout(wait) == Err(RecvTimeoutError::Timeout)
}

/// A time to come, by both clocks: the steady one stands still while a laptop sleeps, and the other can be set.
pub struct Moment {
    steady: Instant,
    clock: SystemTime,
}

impl Moment {
    fn now() -> Self {
        Self {
            steady: Instant::now(),
            clock: SystemTime::now(),
        }
    }

    fn plus(&self, duration: Duration) -> Self {
        Self {
            steady: self.steady + duration,
            clock: self.clock + duration,
        }
    }

    fn left(&self) -> Duration {
        let steady = self.steady.saturating_duration_since(Instant::now());
        let clock = self.clock.duration_since(SystemTime::now()).unwrap_or_default();

        steady.min(clock)
    }

    fn is_past(&self) -> bool {
        self.left().is_zero()
    }
}
