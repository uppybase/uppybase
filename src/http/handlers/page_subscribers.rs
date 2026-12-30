use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use serde::Serialize;
use serde_json::json;

use crate::actions::logs::{self, Event};
use crate::actions::page_subscribers as subscriber_actions;
use crate::actions::{mail_log, page_mails};
use crate::http::toast;
use crate::models::{PageSubscriber, StatusPage};

const PER_PAGE: u64 = 50;

#[laravel::query]
#[derive(Serialize)]
pub struct IndexQuery {
    /// Part of an address.
    #[validate(max_length(100))]
    search: Option<String>,
}

pub async fn index(status_page: StatusPage, Query(query): Query<IndexQuery>) -> laravel::Result<Page> {
    let search = query.search.as_deref().map(str::trim).filter(|term| !term.is_empty());
    let subscribers = PageSubscriber::query()
        .filter(PageSubscriber::status_page_id.eq(status_page.id))
        .filter(search.map(|term| PageSubscriber::email.contains(term)))
        .order_by(PageSubscriber::created_at.desc())
        .order_by(PageSubscriber::id.desc())
        .cursor_paginate(PER_PAGE)
        .await?
        .appends(&query);

    Ok(inertia::render(
        "status-pages/Subscribers",
        props! {
            page => json!({
                "id": status_page.id,
                "name": status_page.name,
                "subscriptions_enabled": status_page.subscriptions_enabled,
            }),
            subscribers,
            count => subscriber_actions::count(&status_page).await?,
            search => query.search,
            mailings => page_mails::latest(&status_page).await?,
            is_stuck => page_mails::are_stuck().await?,
        },
    ))
}

pub async fn destroy(status_page: StatusPage, page_subscriber: PageSubscriber) -> laravel::Result<Redirect> {
    if page_subscriber.status_page_id != status_page.id {
        return Err(laravel::abort(404));
    }

    toast::info("subscriber_removed", &page_subscriber.email)?;
    page_subscriber.delete().await?;
    mail_log::forget_former_subscribers().await?;
    // Without the address: whoever is removed should not live on in the log.
    logs::record(Event::SubscriberRemoved).on(&status_page).await?;

    Ok(Redirect::back())
}
