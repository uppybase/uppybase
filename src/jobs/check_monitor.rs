use laravel::prelude::*;
use laravel::queue::{Queueable, job};
use laravel::str::Uuid;

use crate::actions::{installation, maintenance, monitors, probes};
use crate::models::{InstallationRole, Monitor, Probe};

#[derive(Queueable)]
pub struct CheckMonitor {
    pub monitor_id: Uuid,
}

#[job(timeout = 2.minutes())]
impl CheckMonitor {
    async fn handle(self) -> laravel::Result<()> {
        if is_retired().await? {
            return Ok(());
        }

        let Some(mut monitor) = Monitor::find(self.monitor_id).await? else {
            return Ok(());
        };

        if monitor.paused || maintenance::current().await?.covers(monitor.id) {
            return Ok(());
        }

        if *monitor.probe == Probe::Push && monitors::defer_push_after_maintenance(&mut monitor).await? {
            return Ok(());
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
