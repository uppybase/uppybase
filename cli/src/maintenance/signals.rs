//! Signals to uppy while it runs a command.

use std::io;
use std::sync::mpsc::Sender;
use std::thread;

use super::run::Event;

#[derive(Clone, Copy, Debug)]
pub struct Signal {
    pub number: i32,
    /// The terminal sends Ctrl+C to the command as well, so passing it on would send it twice.
    pub is_from_terminal: bool,
}

#[cfg(unix)]
pub use unix::{ends_uppy, forward, listen};

#[cfg(unix)]
mod unix {
    use super::*;

    use signal_hook::consts::{SIGCHLD, SIGHUP, SIGINT, SIGQUIT, SIGTERM, SIGUSR1, SIGUSR2};
    use signal_hook::iterator::SignalsInfo;
    use signal_hook::iterator::exfiltrator::WithOrigin;
    use signal_hook::low_level::siginfo::Origin;

    pub fn listen(events: Sender<Event>) -> io::Result<()> {
        // What was ignored stays ignored, for uppy and so for the command: that is how nohup works.
        let mut wanted: Vec<i32> = [SIGINT, SIGTERM, SIGHUP, SIGQUIT, SIGUSR1, SIGUSR2]
            .into_iter()
            .filter(|signal| !is_ignored(*signal))
            .collect();
        wanted.push(SIGCHLD);
        let mut signals = SignalsInfo::<WithOrigin>::new(wanted)?;

        thread::spawn(move || {
            for origin in signals.forever() {
                let event = match origin.signal {
                    SIGCHLD => Event::ChildChanged,
                    number => Event::Signal(Signal {
                        number,
                        is_from_terminal: matches!(number, SIGINT | SIGQUIT) && was_typed(&origin),
                    }),
                };
                if events.send(event).is_err() {
                    break;
                }
            }
        });

        Ok(())
    }

    /// Linux says that a signal comes from the kernel and not from another process.
    #[cfg(target_os = "linux")]
    fn was_typed(origin: &Origin) -> bool {
        origin.process.is_none()
    }

    /// macOS names the terminal program as the sender, just like a program that uses kill. So this goes by whether uppy
    /// is what Ctrl+C in its terminal would reach.
    #[cfg(not(target_os = "linux"))]
    fn was_typed(_: &Origin) -> bool {
        use std::os::fd::AsRawFd;

        std::fs::File::open("/dev/tty").is_ok_and(|terminal| {
            // SAFETY: takes the number of a file that is open, and touches no memory.
            unsafe { libc::tcgetpgrp(terminal.as_raw_fd()) == libc::getpgrp() }
        })
    }

    fn is_ignored(signal: i32) -> bool {
        // SAFETY: without a new action this only writes the current one to a struct of the right type.
        unsafe {
            let mut current: libc::sigaction = std::mem::zeroed();
            libc::sigaction(signal, std::ptr::null(), &raw mut current) == 0 && current.sa_sigaction == libc::SIG_IGN
        }
    }

    pub fn ends_uppy(signal: Signal) -> bool {
        !matches!(signal.number, SIGUSR1 | SIGUSR2)
    }

    /// Only for a child that was not waited for yet, as its number may belong to another process after that.
    pub fn forward(child: u32, signal: Signal) {
        let Ok(child) = libc::pid_t::try_from(child) else {
            return;
        };
        // SAFETY: takes two numbers and touches no memory.
        unsafe {
            libc::kill(child, signal.number);
        }
    }
}

#[cfg(not(unix))]
pub use other::{ends_uppy, forward, listen};

#[cfg(not(unix))]
mod other {
    use super::*;

    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    use signal_hook::consts::SIGINT;

    /// Windows tells every program in the console about Ctrl+C, and knows no other signals that matter here.
    pub fn listen(events: Sender<Event>) -> io::Result<()> {
        let pressed = Arc::new(AtomicBool::new(false));
        signal_hook::flag::register(SIGINT, Arc::clone(&pressed))?;

        thread::spawn(move || {
            loop {
                thread::sleep(Duration::from_millis(50));
                let event = match pressed.swap(false, Ordering::Relaxed) {
                    true => Event::Signal(Signal {
                        number: SIGINT,
                        is_from_terminal: true,
                    }),
                    false => Event::ChildChanged,
                };
                if events.send(event).is_err() {
                    break;
                }
            }
        });

        Ok(())
    }

    pub fn ends_uppy(_: Signal) -> bool {
        true
    }

    pub fn forward(_: u32, _: Signal) {}
}
