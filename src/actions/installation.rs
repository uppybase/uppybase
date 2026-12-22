use laravel::model::update;
use laravel::prelude::*;
use laravel::storage;

use crate::actions::logs::{self, Event};
use crate::models::{Installation, InstallationRole, Monitor};

// A file and not a row: it has to outlast the database being replaced.
const HOLD: &str = "move/hold";

/// What this server does. While a copy is being put in place the database may say "active",
/// because that is what the other server was; the server itself stands by all the same.
pub async fn role() -> laravel::Result<InstallationRole> {
    let role = Installation::current().await?.role;

    match role {
        InstallationRole::Active if is_held().await? => Ok(InstallationRole::Standby),
        role => Ok(role),
    }
}

/// Whether this server is the one that checks, alerts and backs up. Everything the app does of
/// its own accord asks here first, so two servers holding the same data never both act on it.
pub async fn is_active() -> laravel::Result<bool> {
    Ok(role().await? == InstallationRole::Active)
}

/// Keeps this server quiet whatever its database says, until [`release`]. A copy puts another
/// server's rows here, role included, so for a moment the database claims this server does the work.
pub async fn hold() -> laravel::Result<()> {
    storage::put(HOLD, "").await
}

pub async fn release() -> laravel::Result<()> {
    if storage::exists(HOLD).await? {
        storage::delete(HOLD).await?;
    }

    Ok(())
}

pub async fn is_held() -> laravel::Result<bool> {
    storage::exists(HOLD).await
}

/// Makes this server the one that does the work. Returns whether it was not already.
pub async fn activate() -> laravel::Result<bool> {
    let mut installation = Installation::current().await?;
    let was_held = is_held().await?;
    release().await?;

    if installation.role == InstallationRole::Active {
        return Ok(was_held);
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

/// Notes where the installation lives now, for the banner on the server it left.
pub async fn remember_destination(moved_to: Option<String>) -> laravel::Result<()> {
    let mut installation = Installation::current().await?;

    update!(installation { moved_to: moved_to }).await?;

    Ok(())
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
