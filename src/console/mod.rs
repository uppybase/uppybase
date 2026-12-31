mod accounts;
mod backups;
mod installation;
mod moves;
mod rebuild_rollups;

use laravel::prelude::*;
use laravel::schedule::{self, Schedule};

use crate::actions::{
    api_keys, backups as backup_actions, installation as installation_actions, mail_log, monitor_selections, monitors,
    page_mails, page_outages, retention,
};
use crate::automations::limits;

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

    schedule
        .call(api_keys::remind_expiring)
        .name("remind-expiring-api-keys")
        .hourly()
        .on_one_runner()
        .without_overlapping_for(10.minutes());

    schedule
        .call(limits::send_due_summaries)
        .name("send-held-alert-summaries")
        .every_minute()
        .on_one_runner()
        .without_overlapping_for(10.minutes());

    schedule
        .call(page_outages::settle)
        .name("settle-page-outages")
        .every_minute()
        .on_one_runner()
        .without_overlapping_for(10.minutes());

    schedule
        .call(page_mails::dispatch_due)
        .name("send-subscriber-mail")
        .every_minute()
        .on_one_runner()
        .without_overlapping_for(10.minutes());

    schedule
        .call(mail_log::close_lost)
        .name("close-lost-mail")
        .every_minute()
        .on_one_runner()
        .without_overlapping_for(10.minutes());

    schedule
        .call(monitor_selections::delete_forgotten)
        .name("delete-forgotten-monitors")
        .hourly()
        .on_one_runner()
        .without_overlapping_for(10.minutes());

    // A flow run whose wake-up job was lost would wait forever, and with it its reminders...
    schedule
        .command("workflow:recover")
        .every_five_minutes()
        .when(installation_actions::is_active);
    schedule.command("workflow:prune").daily();
}
