use laravel::queue::{Queueable, job};
use laravel::str::Uuid;

use crate::automations::{events, matching};

/// Finds the flows a recorded event starts, and starts them.
#[derive(Queueable)]
pub struct MatchFlows {
    pub event_id: Uuid,
}

#[job(queue = "alerts", tries = 5, backoff = [5.seconds(), 30.seconds(), 2.minutes()], timeout = 1.minutes())]
impl MatchFlows {
    async fn handle(self) -> laravel::Result<()> {
        let Some(event) = events::find(self.event_id).await? else {
            return Ok(());
        };

        matching::match_flows(&event).await
    }
}
