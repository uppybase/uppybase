use std::time::Duration;

use laravel::queue::{Queueable, job};
use laravel::str::Uuid;

use crate::actions::logs::{self, Event};
use crate::actions::monitor_selections;

/// Deletes a large selection of monitors, which were paused and marked when someone confirmed it.
#[derive(Queueable)]
pub struct DeleteMonitors {
    pub monitor_ids: Vec<Uuid>,
}

/// After this long the rest goes to the back of the queue, so checks get their turn and a worker that is asked to stop
/// is not kept.
const STRETCH: Duration = Duration::from_secs(20);

#[job(tries = 5, backoff = [10.seconds(), 1.minutes(), 5.minutes()], timeout = 5.minutes())]
impl DeleteMonitors {
    async fn handle(self) -> laravel::Result<()> {
        let left = monitor_selections::delete_for(self.monitor_ids, STRETCH).await?;

        if !left.is_empty() {
            DeleteMonitors { monitor_ids: left }.dispatch().await?;
        }

        Ok(())
    }

    async fn failed(self, error: &laravel::Error) -> laravel::Result<()> {
        logs::record(Event::MonitorsDeleteFailed)
            .by_system()
            .with("error", error.to_string())
            .await
    }
}
