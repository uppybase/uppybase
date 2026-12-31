use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use serde::Serialize;
use serde_json::{Map, Value};

use crate::actions::logs::{self, Event};
use crate::actions::notification_channels::{self as channel_actions, ChannelSettings, host, parts};
use crate::http::handlers::api::filters::KeyFilters;
use crate::http::handlers::notification_channels::ChannelForm;
use crate::models::{ChannelConfig, ChannelKind, ManagedBy, NotificationChannel, RateLimit};

/// A channel as the API shows it. Webhook URLs, tokens, keys and passwords are secrets: of those it says no more than
/// that they are there, and to which host they belong.
#[derive(Serialize)]
pub struct ChannelResource {
    id: Uuid,
    name: String,
    kind: ChannelKind,
    enabled: bool,
    destination: String,
    /// How the channel is set up, as far as that is no secret.
    settings: Value,
    /// The fields that hold a secret, so someone can tell whether one is there.
    secrets_set: Vec<&'static str>,
    /// How many alerts the channel takes per window before further ones are held; null holds nothing back.
    rate_limit: Option<RateLimit>,
    retry_attempts: i16,
    /// The channel an alert goes to when this one could not deliver it; null when there is none.
    backup_channel_id: Option<Uuid>,
    /// What scripts and tools find it by.
    key: Option<String>,
    managed_by: Option<ManagedBy>,
    created_at: Timestamp,
    updated_at: Timestamp,
}

impl ChannelResource {
    pub fn new(channel: NotificationChannel) -> Self {
        let (settings, secrets_set) = open_settings(&channel.config);

        Self {
            destination: destination(&channel.config),
            settings,
            secrets_set,
            rate_limit: channel.rate_limit(),
            retry_attempts: channel.retry_attempts,
            backup_channel_id: channel.backup_channel_id,
            key: channel.key,
            managed_by: channel.managed_by,
            id: channel.id,
            name: channel.name,
            kind: channel.kind,
            enabled: channel.enabled,
            created_at: channel.created_at,
            updated_at: channel.updated_at,
        }
    }
}

pub async fn index(Query(filters): Query<KeyFilters>) -> laravel::Result<Json<Vec<ChannelResource>>> {
    let managed_by = filters.managed_by()?;
    let channels = NotificationChannel::query()
        .filter(filters.key()?.map(|key| NotificationChannel::key.eq(key)))
        .filter(managed_by.map(|by| by.matches(NotificationChannel::managed_by)))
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
    let saved = channel_actions::update(notification_channel, settings(form)).await?;
    saved.log(Event::ChannelCreated, Event::ChannelUpdated).await?;

    Ok(Json(ChannelResource::new(saved.into_inner())))
}

/// The settings in a form for a channel that may exist already: responses leave its secrets out, so what comes back
/// without them keeps the stored ones.
pub fn settings(form: ChannelForm) -> ChannelSettings {
    let settings = form.settings();
    let kind = settings.kind;

    ChannelSettings {
        destination: settings
            .destination
            .filter(|destination| !destination.is_empty_for(kind)),
        keeps_secrets: true,
        ..settings
    }
}

pub async fn destroy(notification_channel: NotificationChannel) -> laravel::Result<StatusCode> {
    let entry = logs::record(Event::ChannelDeleted).on(&notification_channel);
    notification_channel.delete().await?;
    entry.await?;

    Ok(StatusCode::NO_CONTENT)
}

/// What may be shown of a destination, and which of its fields hold something that may not.
fn open_settings(config: &ChannelConfig) -> (Value, Vec<&'static str>) {
    let parts = parts(config);
    let secrets = parts.iter().filter(|part| part.secret.is_some());
    let secrets_set = secrets.map(|part| part.field).collect();
    let settings: Map<String, Value> = parts
        .into_iter()
        .filter(|part| part.is_open)
        .map(|part| (part.field.to_owned(), part.shown))
        .collect();

    (Value::Object(settings), secrets_set)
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
