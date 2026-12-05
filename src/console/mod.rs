mod backups;
mod rebuild_rollups;

use laravel::prelude::*;
use laravel::schedule::{self, Schedule};

use crate::actions::{backups as backup_actions, monitors, retention};

#[schedule::tasks]
fn schedule(schedule: &mut Schedule) {
    // A lock left behind by a killed scheduler must not stop monitoring, so it expires quickly...
    schedule
        .call(monitors::dispatch_due)
        .name("dispatch-due-checks")
        .every_five_seconds()
        .without_overlapping_for(1.minutes());

    schedule
        .call(retention::prune)
        .name("prune-check-history")
        .hourly()
        .without_overlapping_for(2.hours());

    schedule
        .call(backup_actions::dispatch_due)
        .name("dispatch-due-backup")
        .every_minute()
        .on_one_runner()
        .without_overlapping_for(10.minutes());
}
