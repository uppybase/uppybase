use laravel::pagination::CursorPaginator;
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use laravel::validation::invalid;

use crate::models::Incident;

#[laravel::query]
pub struct IncidentFilters {
    /// Only incidents that are still unresolved.
    #[default]
    open: bool,
    /// Only incidents that started at or after this RFC 3339 instant. Kept as text so a typo is rejected instead of ignored.
    since: Option<String>,
    #[default = 50]
    #[validate(between(1, 200))]
    per_page: u64,
}

/// Incidents across every monitor, newest first.
pub async fn index(Query(filters): Query<IncidentFilters>) -> laravel::Result<Json<CursorPaginator<Incident>>> {
    Ok(Json(filters.page(None).await?))
}

pub async fn show(incident: Incident) -> Json<Incident> {
    Json(incident)
}

impl IncidentFilters {
    pub async fn page(self, monitor_id: Option<Uuid>) -> laravel::Result<CursorPaginator<Incident>> {
        let since = self.since()?;

        let incidents = Incident::query()
            .filter(monitor_id.map(|id| Incident::monitor_id.eq(id)))
            .filter(self.open.then(|| Incident::resolved_at.is_null()))
            .filter(since.map(|since| Incident::started_at.ge(since)))
            .order_by(Incident::started_at.desc())
            .order_by(Incident::id.desc())
            .cursor_paginate(self.per_page)
            .await?;

        Ok(incidents.with_query_string())
    }

    fn since(&self) -> laravel::Result<Option<Timestamp>> {
        let Some(since) = &self.since else {
            return Ok(None);
        };

        match since.parse() {
            Ok(since) => Ok(Some(since)),
            Err(_) => invalid!(since => "The since field must be an RFC 3339 date-time, such as 2026-01-31T09:00:00Z."),
        }
    }
}
