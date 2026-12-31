//! Alerts have a queue of their own, so they never wait for a check to finish. Whoever runs `queue:work` for the
//! checks gets a second worker for that queue along with it, whatever queues the command names: an installation may
//! run a new image with a `compose.yaml` that knows nothing of this queue, and its alerts must go out all the same.

use laravel::foundation::{self, Host};
use laravel::prelude::*;
use laravel::process::{OutputKind, Process, RunningProcess};
use laravel::task;

use crate::config::workers::Workers;

/// The queue of everything between noticing trouble and telling of it. The jobs name it themselves, in `#[job]`.
pub const QUEUE: &str = "alerts";

/// How long the worker for alerts may take to finish what it is sending. That is twice the longest attempt at an alert,
/// as one that runs out of time still passes the alert to the backup.
pub const STOP_SECONDS: i64 = 60;

/// Whether this process is the worker for alerts and nothing else.
pub fn is_alert_worker(host: &Host) -> bool {
    matches!(host, Host::Worker { queues, .. } if queues.iter().all(|queue| queue == QUEUE))
}

/// Whether this process should have a worker for alerts beside it.
pub fn is_needed_by(host: &Host) -> bool {
    host.is_worker() && !is_alert_worker(host)
}

/// Runs the worker for alerts until it ends or this process shuts down. As a tick it starts again after it ended.
pub async fn run() -> laravel::Result<()> {
    let concurrency = laravel::config().section::<Workers>().alert_concurrency.max(1);
    let mut command = vec![std::env::current_exe()?.into_os_string(), "queue:work".into()];
    if let Some(Host::Worker { connection, .. }) = foundation::host() {
        command.push(connection.into());
    }
    command.push(format!("--queue={QUEUE}").into());
    command.push(format!("--concurrency={concurrency}").into());

    let mut worker = Process::new(command).forever().quietly().start()?;

    let is_stopping = task::select! {
        () = pass_on_output(&mut worker) => false,
        () = shutdown() => true,
    };

    if is_stopping {
        worker.stop(STOP_SECONDS.seconds()).await?;
    } else {
        worker.wait().await?.ensure_successful()?;
    }

    Ok(())
}

async fn pass_on_output(worker: &mut RunningProcess) {
    worker
        .wait_until(|output| {
            match output.kind() {
                OutputKind::Stdout => print!("{}", output.text()),
                OutputKind::Stderr => eprint!("{}", output.text()),
            }

            false
        })
        .await;
}

/// Background work is refused from the moment the application shuts down, which is once the checks in progress are
/// done. Until then alerts keep going out.
async fn shutdown() {
    while task::background(async { Ok(()) }).is_ok() {
        task::sleep(1.seconds()).await;
    }
}
