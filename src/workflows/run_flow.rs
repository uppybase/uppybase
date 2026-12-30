use laravel::queue::Queueable;
use laravel::str::Uuid;
use laravel::workflow::{Run, workflow};

use crate::automations::runtime::{self, Driver};

/// One event going through one flow, for as long as that takes.
#[derive(Queueable)]
pub struct RunFlow {
    pub flow_run_id: Uuid,
}

#[workflow(name = "automations.run_flow", queue = "alerts")]
impl RunFlow {
    async fn handle(self, run: &Run) -> laravel::Result<()> {
        Box::pin(runtime::run(self.flow_run_id, &Driver::Durable(run))).await
    }

    async fn failed(self, error: &laravel::Error) -> laravel::Result<()> {
        runtime::fail(self.flow_run_id, error.to_string()).await
    }
}
