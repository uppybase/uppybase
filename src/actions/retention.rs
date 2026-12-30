use laravel::db;
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::civil::Date;

use crate::actions::{mail_log, page_mails, page_subscribers};
use crate::config::retention::Retention;

const CHUNK: i64 = 5_000;

/// Deletes raw check results, daily rollups and log entries and sent mail that have outlived their retention, and addresses
/// nobody confirmed.
/// Raw results go a chunk per statement and monitor, so each delete is short and walks the `(monitor_id, checked_at)` index.
pub async fn prune() -> laravel::Result<()> {
    let results_cutoff = results_cutoff()?;
    let rollups_cutoff = cutoff(laravel::config().section::<Retention>().rollup_days)?;
    let chunk = CHUNK;

    let monitors = db::query!("SELECT id FROM monitors").select().await?;

    for monitor in monitors {
        let monitor_id: Uuid = monitor.try_get("id")?;

        loop {
            let deleted = db::query!(
                "DELETE FROM check_results WHERE id IN (
                     SELECT id FROM check_results
                     WHERE monitor_id = {monitor_id} AND checked_at < {results_cutoff}
                     LIMIT {chunk}
                 )"
            )
            .delete()
            .await?;

            if deleted < CHUNK as u64 {
                break;
            }
        }
    }

    db::query!("DELETE FROM check_rollups WHERE day < {rollups_cutoff}")
        .delete()
        .await?;

    page_subscribers::prune().await?;
    page_mails::prune().await?;
    mail_log::prune(laravel::config().section::<Retention>().mail_log_days).await?;

    prune_log().await
}

/// Entries about checks and alerts go first; who did what is kept longer.
async fn prune_log() -> laravel::Result<()> {
    let operational_cutoff = cutoff(laravel::config().section::<Retention>().log_days)?;
    let audit_cutoff = cutoff(laravel::config().section::<Retention>().audit_log_days)?;
    let chunk = CHUNK;

    loop {
        let deleted = db::query!(
            "DELETE FROM log_entries WHERE id IN (
                 SELECT id FROM log_entries
                 WHERE (category IN ('check', 'alert') AND created_at < {operational_cutoff})
                    OR (category NOT IN ('check', 'alert') AND created_at < {audit_cutoff})
                 LIMIT {chunk}
             )"
        )
        .delete()
        .await?;

        if deleted < CHUNK as u64 {
            return Ok(());
        }
    }
}

/// The first UTC day whose raw results are kept in full; everything before it is pruned.
pub fn results_cutoff() -> laravel::Result<Date> {
    cutoff(laravel::config().section::<Retention>().check_results_days)
}

fn cutoff(days: i64) -> laravel::Result<Date> {
    Ok(laravel::time::today().checked_sub(days.max(1).days())?)
}
