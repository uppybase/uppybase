use laravel::event::{Event, listener};
use laravel::model::{Created, Deleted, Updated};

use crate::actions::alerts::Alert;
use crate::events::{CertificateExpiring, CertificateRenewed, MonitorStatusChanged, MonitorStillDown};
use crate::jobs::SendAlert;
use crate::models::{Incident, Monitor, NotificationChannel, StatusPage};

/// Each channel gets its own job, so one unreachable channel retries without re-sending to the others.
#[listener(queued)]
pub async fn alert_channels(event: Event<MonitorStatusChanged>) -> laravel::Result<()> {
    let (Some(monitor), Some(incident)) = (
        Monitor::find(event.monitor_id).await?,
        Incident::find(event.incident_id).await?,
    ) else {
        return Ok(());
    };

    send(&monitor, Alert::for_incident(&monitor, &incident)?).await
}

#[listener(queued)]
pub async fn remind_channels(event: Event<MonitorStillDown>) -> laravel::Result<()> {
    let (Some(monitor), Some(incident)) = (
        Monitor::find(event.monitor_id).await?,
        Incident::find(event.incident_id).await?,
    ) else {
        return Ok(());
    };

    // The monitor may have recovered while this waited in the queue...
    if incident.resolved_at.is_some() {
        return Ok(());
    }

    send(&monitor, Alert::reminder(&monitor, &(&incident).into())?).await
}

#[listener(queued)]
pub async fn warn_channels_of_an_expiring_certificate(event: Event<CertificateExpiring>) -> laravel::Result<()> {
    let Some(monitor) = Monitor::find(event.monitor_id).await? else {
        return Ok(());
    };
    let Some(expires_at) = monitor.certificate_expires_at else {
        return Ok(());
    };

    send(&monitor, Alert::certificate_expiring(&monitor, expires_at)?).await
}

#[listener(queued)]
pub async fn tell_channels_of_a_renewed_certificate(event: Event<CertificateRenewed>) -> laravel::Result<()> {
    let Some(monitor) = Monitor::find(event.monitor_id).await? else {
        return Ok(());
    };
    let Some(expires_at) = monitor.certificate_expires_at else {
        return Ok(());
    };

    send(&monitor, Alert::certificate_renewed(&monitor, expires_at)?).await
}

async fn send(monitor: &Monitor, alert: Alert) -> laravel::Result<()> {
    let channels = if monitor.alert_all_channels {
        NotificationChannel::query()
            .filter(NotificationChannel::enabled.eq(true))
            .get()
            .await?
    } else {
        monitor
            .notification_channels()
            .query()
            .filter(NotificationChannel::enabled.eq(true))
            .get()
            .await?
    };

    for channel in channels {
        SendAlert {
            channel_id: channel.id,
            alert: alert.clone(),
        }
        .dispatch()
        .await?;
    }

    Ok(())
}

// Every write path, the API's included, changes which page a custom domain serves.
#[listener]
pub async fn forget_created_status_page_domains(_event: Event<Created<StatusPage>>) -> laravel::Result<()> {
    StatusPage::forget_custom_domains().await
}

#[listener]
pub async fn forget_updated_status_page_domains(_event: Event<Updated<StatusPage>>) -> laravel::Result<()> {
    StatusPage::forget_custom_domains().await
}

#[listener]
pub async fn forget_deleted_status_page_domains(_event: Event<Deleted<StatusPage>>) -> laravel::Result<()> {
    StatusPage::forget_custom_domains().await
}
