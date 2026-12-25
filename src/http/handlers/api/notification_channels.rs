use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use serde::Serialize;

use crate::actions::logs::{self, Event};
use crate::actions::notification_channels as channel_actions;
use crate::http::handlers::notification_channels::ChannelForm;
use crate::models::{ChannelConfig, ChannelKind, NotificationChannel, RateLimit};

/// A channel as the API shows it: webhook URLs and bot tokens are secrets, so only a hint of the destination leaves the server.
#[derive(Serialize)]
pub struct ChannelResource {
    id: Uuid,
    name: String,
    kind: ChannelKind,
    enabled: bool,
    destination: String,
    /// How many alerts the channel takes per window before further ones are held; null holds nothing back.
    rate_limit: Option<RateLimit>,
    retry_attempts: i16,
    /// The channel an alert goes to when this one could not deliver it; null when there is none.
    backup_channel_id: Option<Uuid>,
    created_at: Timestamp,
    updated_at: Timestamp,
}

impl ChannelResource {
    pub fn new(channel: NotificationChannel) -> Self {
        Self {
            destination: destination(&channel.config),
            rate_limit: channel.rate_limit(),
            retry_attempts: channel.retry_attempts,
            backup_channel_id: channel.backup_channel_id,
            id: channel.id,
            name: channel.name,
            kind: channel.kind,
            enabled: channel.enabled,
            created_at: channel.created_at,
            updated_at: channel.updated_at,
        }
    }
}

pub async fn index() -> laravel::Result<Json<Vec<ChannelResource>>> {
    let channels = NotificationChannel::query()
        .order_by(NotificationChannel::name.asc())
        .order_by(NotificationChannel::id.asc())
        .get()
        .await?;

    Ok(Json(channels.into_iter().map(ChannelResource::new).collect()))
}

pub async fn store(Valid(form): Valid<ChannelForm>) -> laravel::Result<(StatusCode, Json<ChannelResource>)> {
    let channel = channel_actions::create(form.settings()).await?;
    logs::record(Event::ChannelCreated).on(&channel).await?;

    Ok((StatusCode::CREATED, Json(ChannelResource::new(channel))))
}

pub async fn show(notification_channel: NotificationChannel) -> Json<ChannelResource> {
    Json(ChannelResource::new(notification_channel))
}

pub async fn update(
    notification_channel: NotificationChannel,
    Valid(form): Valid<ChannelForm>,
) -> laravel::Result<Json<ChannelResource>> {
    let mut settings = form.settings();
    let kind = settings.kind;
    settings.destination = settings
        .destination
        .filter(|destination| !destination.is_empty_for(kind));

    let channel = channel_actions::update(notification_channel, settings).await?;
    logs::record(Event::ChannelUpdated).on(&channel).await?;

    Ok(Json(ChannelResource::new(channel)))
}

pub async fn destroy(notification_channel: NotificationChannel) -> laravel::Result<StatusCode> {
    let entry = logs::record(Event::ChannelDeleted).on(&notification_channel);
    notification_channel.delete().await?;
    entry.await?;

    Ok(StatusCode::NO_CONTENT)
}

fn destination(config: &ChannelConfig) -> String {
    match config {
        ChannelConfig::Email { to } => to.clone(),
        ChannelConfig::Telegram { chat_id, .. } => chat_id.clone(),
        ChannelConfig::Slack { webhook_url }
        | ChannelConfig::Discord { webhook_url }
        | ChannelConfig::Teams { webhook_url }
        | ChannelConfig::Mattermost { webhook_url }
        | ChannelConfig::GoogleChat { webhook_url } => host(webhook_url),
        ChannelConfig::Webhook { url }
        | ChannelConfig::Ntfy { url, .. }
        | ChannelConfig::Gotify { url, .. }
        | ChannelConfig::Apprise { url, .. } => host(url),
        ChannelConfig::Matrix { homeserver, .. } => host(homeserver),
        ChannelConfig::Pushover { .. } => "api.pushover.net".into(),
        ChannelConfig::Pagerduty { .. } => "events.pagerduty.com".into(),
    }
}

// Paths and query strings of webhook URLs carry their tokens, and so can credentials before an `@`...
fn host(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();

    authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host)
        .to_string()
}
