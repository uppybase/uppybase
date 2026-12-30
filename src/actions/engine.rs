use std::sync::Once;

use laravel::cache;
use laravel::config::Config;
use laravel::config::cache::StoreConfig;
use laravel::config::queue::ConnectionConfig;
use laravel::prelude::*;
use serde::Serialize;

const SCHEDULER: &str = "engine:scheduler";
const WORKER: &str = "engine:worker";
const ALERT_WORKER: &str = "engine:alert-worker";

/// Whether the two background processes that make monitoring happen have reported in lately.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct Health {
    pub scheduler: bool,
    /// Both of its halves: the one for checks and the one for alerts.
    pub worker: bool,
}

pub async fn health() -> laravel::Result<Health> {
    Ok(Health {
        scheduler: cache::get::<bool>(SCHEDULER).await?.is_some(),
        worker: cache::get::<bool>(WORKER).await?.is_some() && cache::get::<bool>(ALERT_WORKER).await?.is_some(),
    })
}

// Each beat expires on its own, so a process that dies simply stops being reported as alive...
pub async fn beat_scheduler() -> laravel::Result<()> {
    warn_of_split_cache();
    cache::put(SCHEDULER, true, 60.seconds()).await
}

pub async fn beat_worker() -> laravel::Result<()> {
    warn_of_split_cache();
    cache::put(WORKER, true, 60.seconds()).await
}

pub async fn beat_alert_worker() -> laravel::Result<()> {
    cache::put(ALERT_WORKER, true, 60.seconds()).await
}

/// Whether every process has a cache of its own although they work together. The scheduler then never learns that a
/// check it queued has run, and passes the monitor over until its lock expires.
pub fn has_split_cache(config: &Config) -> bool {
    let is_in_memory = matches!(
        config.cache.stores.get(&config.cache.default),
        Some(StoreConfig::Memory)
    );
    let runs_on_the_spot = matches!(
        config.queue.connections.get(&config.queue.default),
        Some(ConnectionConfig::Sync)
    );

    is_in_memory && !runs_on_the_spot
}

fn warn_of_split_cache() {
    static WARNED: Once = Once::new();

    if !has_split_cache(&laravel::config()) {
        return;
    }

    WARNED.call_once(|| {
        tracing::error!(
            "CACHE_STORE is `memory`, which the scheduler and the worker cannot share: most monitors are checked only \
             once every 15 minutes. Set CACHE_STORE to `redis` or `database` and restart every process."
        );
    });
}
