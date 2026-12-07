//! Whose automations a query sees. Teams come later; until then everything belongs to the one
//! installation, and adding teams means changing only this file.

use laravel::db::Builder;
use laravel::str::Uuid;

use crate::models::{AlertDelivery, Flow, FlowRun, FlowTrigger, RecordedEvent};

/// The team new rows are written for.
pub fn team_id() -> Option<Uuid> {
    None
}

/// The flows that have not been archived.
pub fn flows() -> Builder<Flow> {
    Flow::query().filter(Flow::archived_at.is_null())
}

pub fn triggers() -> Builder<FlowTrigger> {
    FlowTrigger::query()
}

pub fn runs() -> Builder<FlowRun> {
    FlowRun::query()
}

pub fn events() -> Builder<RecordedEvent> {
    RecordedEvent::query()
}

pub fn deliveries() -> Builder<AlertDelivery> {
    AlertDelivery::query()
}
