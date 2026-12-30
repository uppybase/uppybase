//! Ids in a request that point at something else. A script that names something that is not there made a mistake, and
//! has nobody looking at a form to notice that it was dropped.

use laravel::db::{self, col};
use laravel::model::Model;
use laravel::str::Uuid;
use laravel::validation::invalid;

/// Refuses the request when any of these does not exist, and says which.
pub async fn ensure_known<M: Model<Key = Uuid>>(
    field: &str,
    what: &str,
    ids: impl IntoIterator<Item = Uuid>,
) -> laravel::Result<()> {
    let ids: Vec<Uuid> = ids.into_iter().collect();

    if ids.is_empty() {
        return Ok(());
    }

    let known: Vec<Uuid> = db::table(M::META.table)
        .filter(col("id").is_in(&ids))
        .pluck("id")
        .await?;

    unknown(field, what, ids.into_iter().filter(|id| !known.contains(id)))
}

/// Refuses the request over these, unless there are none.
pub fn unknown(field: &str, what: &str, missing: impl IntoIterator<Item = Uuid>) -> laravel::Result<()> {
    let mut missing: Vec<String> = missing.into_iter().map(|id| id.to_string()).collect();
    missing.sort();
    missing.dedup();

    if !missing.is_empty() {
        invalid!(field.to_string() => format!("These {what} do not exist: {}.", missing.join(", ")));
    }

    Ok(())
}
