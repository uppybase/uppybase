use laravel::prelude::*;
use laravel::queue::{Queueable, job};
use laravel::str::Uuid;

use crate::actions::{heartbeats, installation, maintenance, monitors, probes};
use crate::models::{InstallationRole, Monitor, ProbeKind};

#[derive(Queueable)]
pub struct CheckMonitor {
    pub monitor_id: Uuid,
}

// One check per monitor is queued or running at a time. A job that ends, or whose worker was killed, makes room for the
// next by itself; the limit is for one that vanished from the queue. It is well past the longest wait a busy worker
// causes, or the monitors it is behind on would pile up again.
#[job(timeout = 2.minutes(), unique_for = 15.minutes())]
impl CheckMonitor {
    fn unique_id(&self) -> Uuid {
        self.monitor_id
    }

    async fn handle(self) -> laravel::Result<()> {
        if is_retired().await? {
            return Ok(());
        }

        let Some(monitor) = Monitor::find(self.monitor_id).await? else {
            return Ok(());
        };

        if monitor.paused || maintenance::current().await?.covers(monitor.id) {
            return Ok(());
        }

        if monitor.probe.kind() == ProbeKind::Push {
            return heartbeats::check(monitor).await;
        }

        let outcome = probes::run(&monitor.probe, monitor.timeout_seconds.seconds()).await;
        let outcome = if monitor.inverted { outcome.inverted() } else { outcome };

        // A move takes its last dump right after this server retires, so nothing is recorded after that.
        if is_retired().await? {
            return Ok(());
        }

        monitors::record(monitor, outcome).await?;

        Ok(())
    }
}

async fn is_retired() -> laravel::Result<bool> {
    Ok(installation::role().await? == InstallationRole::Retired)
}
