use laravel::model::update;
use laravel::prelude::*;

use crate::actions::logs::{self, Event};
use crate::models::{Installation, InstallationRole, Monitor};

pub async fn role() -> laravel::Result<InstallationRole> {
    Ok(Installation::current().await?.role)
}

/// Whether this server is the one that checks, alerts and backs up. Everything the app does of
/// its own accord asks here first, so two servers holding the same data never both act on it.
pub async fn is_active() -> laravel::Result<bool> {
    Ok(role().await? == InstallationRole::Active)
}

/// Makes this server the one that does the work. Returns whether it was not already.
pub async fn activate() -> laravel::Result<bool> {
    let mut installation = Installation::current().await?;

    if installation.role == InstallationRole::Active {
        return Ok(false);
    }

    update!(installation {
        role: InstallationRole::Active,
        moved_to: None,
    })
    .await?;
    await_heartbeats_afresh().await?;

    logs::record(Event::InstallationActivated).by_system().await?;

    Ok(true)
}

/// Keeps this server from acting on the data it holds until it is activated.
pub async fn stand_by() -> laravel::Result<()> {
    let mut installation = Installation::current().await?;

    update!(installation {
        role: InstallationRole::Standby,
        moved_to: None,
    })
    .await?;

    logs::record(Event::InstallationStoodBy).by_system().await
}

/// Stops this server's work because another one took it over. Returns whether it was not retired already.
pub async fn retire(moved_to: Option<String>) -> laravel::Result<bool> {
    let mut installation = Installation::current().await?;

    if installation.role == InstallationRole::Retired {
        return Ok(false);
    }

    update!(installation {
        role: InstallationRole::Retired,
        moved_to: moved_to.clone(),
    })
    .await?;

    logs::record(Event::InstallationRetired)
        .by_system()
        .with("moved_to", moved_to)
        .await?;

    Ok(true)
}

// While no server was listening here, heartbeats went elsewhere or nowhere, so silence only counts from now...
async fn await_heartbeats_afresh() -> laravel::Result<()> {
    let now = laravel::now();
    let reporting = Monitor::query().filter(Monitor::push_token.is_not_null()).get().await?;

    for mut monitor in reporting {
        let deadline = now
            .plus((monitor.interval_seconds + monitor.timeout_seconds).seconds())
            .timestamp();

        if monitor.next_check_at < deadline {
            update!(monitor {
                next_check_at: deadline
            })
            .await?;
        }
    }

    Ok(())
}
