//! Carries out a plan.

use laravel::model::row;
use laravel::str::Uuid;

use super::document::Kind;
use super::plan::{Action, Labels, Plan, Steps, Update};
use crate::actions::logs::{self, Event};
use crate::actions::monitors::{self, Links, MonitorSettings};
use crate::actions::notification_channels::{self as channels, Wanted};
use crate::actions::services::{self, Stored};
use crate::actions::{changes, environments, maintenance, monitor_selections, status_pages};
use crate::models::{
    MaintenanceWindow, Monitor, MonitorEnvironment, MonitorGroup, NotificationChannel, Service, StatusPage, Tag,
    TagColor,
};

/// Writes everything in the plan, which nobody else can change by now.
pub async fn write(plan: &mut Plan, api_key_id: Option<Uuid>) -> laravel::Result<()> {
    make_labels(&plan.labels).await?;
    Box::pin(write_channels(std::mem::take(&mut plan.channels))).await?;
    Box::pin(write_monitors(std::mem::take(&mut plan.monitors))).await?;
    Box::pin(write_services(std::mem::take(&mut plan.services))).await?;
    Box::pin(write_pages(std::mem::take(&mut plan.pages))).await?;
    Box::pin(write_windows(std::mem::take(&mut plan.windows), api_key_id)).await?;
    Box::pin(clear_up(plan)).await?;
    plan.tell_new_ids();

    Ok(())
}

async fn make_labels(labels: &Labels) -> laravel::Result<()> {
    if !labels.tags.is_empty() {
        let tag = |(id, name): &(Uuid, String)| {
            row!(Tag {
                id: *id,
                name,
                color: TagColor::for_name(name)
            })
        };
        Tag::insert(labels.tags.iter().map(tag)).await?;
    }
    if !labels.groups.is_empty() {
        let group = |(id, name): &(Uuid, String)| row!(MonitorGroup { id: *id, name });
        MonitorGroup::insert(labels.groups.iter().map(group)).await?;
    }
    if !labels.environments.is_empty() {
        let environment = |(id, name): &(Uuid, String)| {
            row!(MonitorEnvironment {
                id: *id,
                name,
                color: environments::default_color(name)
            })
        };
        MonitorEnvironment::insert(labels.environments.iter().map(environment)).await?;
    }

    Ok(())
}

/// A channel can have one as its backup that comes later in the document, so new ones get theirs once all exist.
async fn write_channels(steps: Steps<NotificationChannel, Wanted>) -> laravel::Result<()> {
    let mut backups = Vec::new();

    for (id, mut wanted) in steps.create {
        let backup_id = wanted.backup_channel_id.take();
        let channel = channels::add(id, wanted).await?;
        logs::record(Event::ChannelCreated).on(&channel).await?;
        backups.extend(backup_id.map(|backup_id| (channel, backup_id)));
    }

    for (mut channel, backup_id) in backups {
        channels::back_up(&mut channel, backup_id).await?;
    }

    for update in steps.update {
        let Update {
            stored: mut channel,
            wanted,
            changes,
            switched,
        } = update;
        let mut fields = changes::logged(&changes);

        if !changes.is_empty() {
            channels::write(&mut channel, wanted).await?;
        }
        if let Some(enabled) = switched {
            if enabled != channel.enabled {
                fields.push("enabled".to_owned());
            }
            channels::switch(&mut channel, enabled).await?;
        }
        if !fields.is_empty() {
            logs::record(Event::ChannelUpdated)
                .on(&channel)
                .with("fields", fields)
                .await?;
        }
    }

    Ok(())
}

async fn write_monitors(steps: Steps<Monitor, (MonitorSettings, Links)>) -> laravel::Result<()> {
    let (mut paused, mut resumed) = (Vec::new(), Vec::new());

    for (id, (settings, links)) in steps.create {
        let monitor = Box::pin(monitors::add(id, settings, links)).await?;
        logs::record(Event::MonitorCreated).on(&monitor).await?;
    }

    for update in steps.update {
        let Update {
            stored: mut monitor,
            wanted: (settings, links),
            changes,
            switched,
        } = update;
        let was_paused = monitor.paused;

        if !changes.is_empty() {
            Box::pin(monitors::write(&mut monitor, settings, links)).await?;
            logs::record(Event::MonitorUpdated)
                .on(&monitor)
                .with("fields", changes::logged(&changes))
                .await?;
        }

        match switched {
            Some(true) => {
                paused.push(monitor.id);
                if !was_paused {
                    logs::record(Event::MonitorPaused).on(&monitor).await?;
                }
            }
            Some(false) => {
                resumed.push(monitor.id);
                logs::record(Event::MonitorResumed).on(&monitor).await?;
            }
            None => {}
        }
    }

    monitors::pause(&paused).await?;
    monitors::resume(&resumed).await?;

    Ok(())
}

/// A service can depend on one that comes later in the document, so new ones are tied to others once all exist.
async fn write_services(steps: Steps<Stored, services::Wanted>) -> laravel::Result<()> {
    let mut needs = Vec::new();

    for (id, wanted) in steps.create {
        needs.push((id, wanted.needs.clone()));
        let service = Box::pin(services::add(id, wanted)).await?;
        logs::record(Event::ServiceCreated).on(&service).await?;
    }

    for update in steps.update {
        let Update {
            mut stored,
            wanted,
            changes,
            switched,
        } = update;

        if !changes.is_empty() {
            Box::pin(services::write(&mut stored, wanted)).await?;
            logs::record(Event::ServiceUpdated)
                .on(&stored.service)
                .with("fields", changes::logged(&changes))
                .await?;
        }
        if let Some(muted) = switched {
            services::switch(&mut stored.service, muted).await?;
        }
    }

    for (id, needs) in needs {
        services::connect(id, &needs).await?;
    }

    Ok(())
}

async fn write_pages(steps: Steps<status_pages::Stored, status_pages::Wanted>) -> laravel::Result<()> {
    for (id, wanted) in steps.create {
        let page = Box::pin(status_pages::add(id, wanted)).await?;
        logs::record(Event::StatusPageCreated).on(&page).await?;
    }

    for update in steps.update {
        let Update {
            mut stored,
            wanted,
            changes,
            switched,
        } = update;
        let mut fields = changes::logged(&changes);

        if !changes.is_empty() {
            Box::pin(status_pages::write(&mut stored, wanted)).await?;
        }
        if let Some(published) = switched {
            if published != stored.page.published {
                fields.push("published".to_owned());
            }
            status_pages::switch(&mut stored.page, published).await?;
        }
        if !fields.is_empty() {
            logs::record(Event::StatusPageUpdated)
                .on(&stored.page)
                .with("fields", fields)
                .await?;
        }
    }

    Ok(())
}

async fn write_windows(
    steps: Steps<maintenance::Stored, maintenance::Wanted>,
    api_key_id: Option<Uuid>,
) -> laravel::Result<()> {
    for (id, wanted) in steps.create {
        let window = Box::pin(maintenance::add(id, wanted, api_key_id)).await?;
        logs::record(Event::MaintenanceCreated).on(&window).await?;
    }

    for mut update in steps.update {
        Box::pin(maintenance::write(&mut update.stored, update.wanted)).await?;
        logs::record(Event::MaintenanceUpdated)
            .on(&update.stored.window)
            .with("fields", changes::logged(&update.changes))
            .await?;
    }

    Ok(())
}

/// Deals with what the document no longer names. What uses something goes before what it uses.
async fn clear_up(plan: &Plan) -> laravel::Result<()> {
    for window in MaintenanceWindow::find_many(plan.ids(Kind::MaintenanceWindow, Action::Delete)).await? {
        logs::record(Event::MaintenanceDeleted).on(&window).await?;
        window.delete().await?;
    }

    let unpublished = plan.ids(Kind::StatusPage, Action::Unpublish);
    status_pages::prune(&unpublished).await?;

    for page in StatusPage::find_many(unpublished).await? {
        logs::record(Event::StatusPageUpdated)
            .on(&page)
            .with("fields", ["published"])
            .await?;
    }
    for page in StatusPage::find_many(plan.ids(Kind::StatusPage, Action::Delete)).await? {
        logs::record(Event::StatusPageDeleted).on(&page).await?;
        status_pages::delete(page).await?;
    }

    for service in Service::find_many(plan.ids(Kind::Service, Action::Delete)).await? {
        logs::record(Event::ServiceDeleted).on(&service).await?;
        services::delete(service).await?;
    }

    let paused = plan.ids(Kind::Monitor, Action::Pause);
    let deleted = Monitor::find_many(plan.ids(Kind::Monitor, Action::Delete)).await?;

    monitors::prune(&paused).await?;

    // Nobody can wait for the results of hundreds of them. The run after this one does not see them anymore...
    if !monitor_selections::delete(&deleted).await? {
        monitor_selections::take_out(&deleted).await?;
    }

    for monitor in Monitor::find_many(paused).await? {
        logs::record(Event::MonitorPaused).on(&monitor).await?;
    }
    for monitor in &deleted {
        logs::record(Event::MonitorDeleted).on(monitor).await?;
    }

    let disabled = plan.ids(Kind::NotificationChannel, Action::Disable);
    channels::prune(&disabled).await?;

    for channel in NotificationChannel::find_many(disabled).await? {
        logs::record(Event::ChannelUpdated)
            .on(&channel)
            .with("fields", ["enabled"])
            .await?;
    }
    for channel in NotificationChannel::find_many(plan.ids(Kind::NotificationChannel, Action::Delete)).await? {
        logs::record(Event::ChannelDeleted).on(&channel).await?;
        channel.delete().await?;
    }

    Ok(())
}
