use laravel::auth::Auth;
use laravel::prelude::*;

use crate::models::{ApiKey, CheckResult, Monitor};

#[laravel::query]
pub struct ResultsQuery {
    /// Deprecated: asks for the first page as a bare list, as the endpoint answered before it was paginated.
    limit: Option<u64>,
    #[default = 50]
    #[validate(between(1, 200))]
    per_page: u64,
}

/// The monitor's check results, newest first. What a job printed can hold secrets, so like backups it takes a key with
/// write access to read it.
pub async fn index(
    auth: Auth<ApiKey>,
    monitor: Monitor,
    Query(query): Query<ResultsQuery>,
) -> laravel::Result<Response> {
    let reads_output = match auth.user().await? {
        Some(key) => key.can_write().await?,
        None => false,
    };
    let as_allowed = |result: CheckResult| if reads_output { result } else { result.without_output() };
    let results = monitor
        .check_results()
        .order_by(CheckResult::checked_at.desc())
        .order_by(CheckResult::id.desc());

    if let Some(limit) = query.limit {
        let results = results.limit(limit.clamp(1, 500)).get().await?;

        return Ok(Json(results.into_iter().map(as_allowed).collect::<Vec<_>>()).into_response());
    }

    let page = results
        .cursor_paginate(query.per_page)
        .await?
        .with_query_string()
        .map(as_allowed);

    Ok(Json(page).into_response())
}
