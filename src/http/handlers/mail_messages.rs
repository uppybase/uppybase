use std::collections::HashMap;

use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::str::Uuid;
use serde::Serialize;

use crate::config::retention::Retention;
use crate::models::{AlertDelivery, MailKind, MailMessage, MailStatus};

const PER_PAGE: u64 = 50;

#[laravel::query]
#[derive(Serialize)]
pub struct IndexQuery {
    status: Option<MailStatus>,
    kind: Option<MailKind>,
    /// Part of the address it went to.
    #[validate(max_length(255))]
    search: Option<String>,
}

pub async fn index(Query(query): Query<IndexQuery>) -> laravel::Result<Page> {
    let search = query
        .search
        .as_deref()
        .map(str::trim)
        .filter(|term| !term.is_empty())
        .map(str::to_lowercase);

    let messages = MailMessage::query()
        .filter(query.status.map(|status| MailMessage::status.eq(status)))
        .filter(query.kind.map(|kind| MailMessage::kind.eq(kind)))
        .filter(search.map(|term| MailMessage::recipient.contains(term)))
        .order_by(MailMessage::created_at.desc())
        .order_by(MailMessage::id.desc())
        .cursor_paginate(PER_PAGE)
        .await?
        .appends(&query);

    let incidents = incidents_of(messages.items()).await?;
    let retention = laravel::config().section::<Retention>().mail_log_days.max(1);

    Ok(inertia::render(
        "settings/MailLog",
        props! {
            messages,
            incidents,
            status => query.status,
            kind => query.kind,
            search => query.search,
            retention_days => retention,
        },
    ))
}

/// The incident each alert on this page is about, by the id of its delivery.
async fn incidents_of(messages: &[MailMessage]) -> laravel::Result<HashMap<Uuid, Uuid>> {
    let deliveries: Vec<Uuid> = messages
        .iter()
        .filter_map(|message| message.alert_delivery_id)
        .collect();

    Ok(AlertDelivery::query()
        .filter(AlertDelivery::id.is_in(deliveries))
        .get()
        .await?
        .into_iter()
        .filter_map(|delivery| Some((delivery.id, delivery.incident_id?)))
        .collect())
}
