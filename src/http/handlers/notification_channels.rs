use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::validation::Sometimes;
use serde_json::{Value, json};

use crate::actions::identity::{Identity, Key};
use crate::actions::logs::{self, Event};
use crate::actions::notification_channels::{self as channel_actions, ChannelSettings, Destination};
use crate::http::toast;
use crate::models::{ChannelKind, ManagedBy, NotificationChannel, RateLimit};

#[laravel::input]
#[validate(authenticated)]
pub struct ChannelForm {
    #[validate(required, max_length(255))]
    name: String,
    kind: ChannelKind,
    enabled: Option<bool>,

    #[validate(email, max_length(255))]
    to: Option<String>,
    #[validate(url, max_length(2048))]
    webhook_url: Option<String>,
    #[validate(url, max_length(2048))]
    url: Option<String>,
    #[validate(max_length(255))]
    bot_token: Option<String>,
    #[validate(max_length(255))]
    chat_id: Option<String>,
    #[validate(max_length(64), regex(r"\A[A-Za-z0-9_-]+\z").message("A topic holds letters, digits, dashes and underscores."))]
    topic: Option<String>,
    #[validate(max_length(255))]
    access_token: Sometimes<Option<String>>,
    #[validate(max_length(255))]
    routing_key: Option<String>,
    #[validate(max_length(255))]
    user_key: Option<String>,
    #[validate(max_length(25), regex(r"\A[A-Za-z0-9_-]+\z").message("A device name holds letters, digits, dashes and underscores."))]
    device: Option<String>,
    emergency: Option<bool>,
    #[validate(url, max_length(2048))]
    homeserver: Option<String>,
    #[validate(max_length(255))]
    room_id: Option<String>,
    #[validate(max_length(128), regex(r"\A[A-Za-z0-9_-]+\z").message("A configuration key holds letters, digits, dashes and underscores."))]
    config_key: Option<String>,
    #[validate(max_length(255), regex(r"\A[A-Za-z0-9 ,_:+&|-]+\z").message("Tags hold letters, digits, dashes and underscores, with a comma or space between them."))]
    tags: Option<String>,
    #[validate(max_length(255), not_regex(":").message("A username cannot hold a colon."))]
    username: Option<String>,
    #[validate(max_length(255))]
    password: Sometimes<Option<String>>,

    /// Left out, a channel keeps its limit; sent as null, it has none.
    rate_limit: Sometimes<Option<RateLimitForm>>,
    #[validate(between(1, 5), label = "number of attempts")]
    retry_attempts: Option<i16>,
    /// Left out, a channel keeps its backup; sent as null, it has none.
    backup_channel_id: Sometimes<Option<Uuid>>,
    /// What scripts and tools find it by. Omitted keeps it, `null` clears it.
    #[validate(Key)]
    key: Sometimes<Option<String>>,
    managed_by: Sometimes<Option<ManagedBy>>,
}

#[laravel::input]
pub struct RateLimitForm {
    #[validate(between(1, 10000), label = "number of alerts")]
    count: i32,
    #[validate(between(60, 86400), label = "window")]
    window_seconds: i32,
}

pub async fn index() -> laravel::Result<Page> {
    let channels = NotificationChannel::query()
        .order_by(NotificationChannel::name.asc())
        .order_by(NotificationChannel::id.asc())
        .get()
        .await?;

    let stranded: Vec<Uuid> = channel_actions::mail_without_a_way_around()
        .await?
        .iter()
        .map(|channel| channel.id)
        .collect();
    let channels: Vec<Value> = channels
        .iter()
        .map(|channel| {
            let mut listing = channel.listing();
            listing["needs_backup"] = json!(stranded.contains(&channel.id));
            listing["managed_by"] = json!(channel.managed_by);

            listing
        })
        .collect();

    Ok(inertia::render("notifications/Index", props! { channels }))
}

pub async fn create() -> laravel::Result<Page> {
    Ok(inertia::render(
        "notifications/Create",
        props! {
            channel => json!({
                "name": "",
                "kind": "slack",
                "enabled": true,
                "rate_limit": { "count": 30, "window_seconds": 600 },
                "retry_attempts": 3,
                "backup_channel_id": null,
            }),
            backups => backup_options(None).await?,
        },
    ))
}

pub async fn store(Valid(form): Valid<ChannelForm>) -> laravel::Result<Redirect> {
    let channel = channel_actions::create(form.settings()).await?;

    logs::record(Event::ChannelCreated).on(&channel).await?;
    toast::success("channel_created", &channel.name)?;

    Ok(redirect!(index))
}

pub async fn edit(channel: NotificationChannel) -> laravel::Result<Page> {
    Ok(inertia::render(
        "notifications/Edit",
        props! { channel => form_values(&channel), managedBy => &channel.managed_by, backups => backup_options(Some(channel.id)).await? },
    ))
}

pub async fn update(channel: NotificationChannel, Valid(form): Valid<ChannelForm>) -> laravel::Result<Redirect> {
    let saved = channel_actions::update(channel, form.settings()).await?;

    saved.log(Event::ChannelCreated, Event::ChannelUpdated).await?;
    let channel = saved.into_inner();
    toast::success("channel_updated", &channel.name)?;

    Ok(redirect!(index))
}

pub async fn destroy(channel: NotificationChannel) -> laravel::Result<Redirect> {
    let entry = logs::record(Event::ChannelDeleted).on(&channel);
    toast::success("channel_deleted", &channel.name)?;
    channel.delete().await?;
    entry.await?;

    Ok(redirect!(index))
}

impl ChannelForm {
    pub fn settings(self) -> ChannelSettings {
        ChannelSettings {
            keeps_secrets: false,
            identity: Identity::new(&self.key, &self.managed_by),
            name: self.name,
            kind: self.kind,
            enabled: self.enabled,
            destination: Some(Destination {
                to: self.to,
                webhook_url: self.webhook_url,
                url: self.url,
                bot_token: self.bot_token,
                chat_id: self.chat_id,
                topic: self.topic,
                access_token: self.access_token.present().cloned(),
                routing_key: self.routing_key,
                user_key: self.user_key,
                device: self.device,
                emergency: self.emergency,
                homeserver: self.homeserver,
                room_id: self.room_id,
                config_key: self.config_key,
                tags: self.tags,
                username: self.username,
                password: self.password.present().cloned(),
            }),
            rate_limit: self.rate_limit.present().map(|limit| {
                limit.as_ref().map(|limit| RateLimit {
                    count: limit.count,
                    window_seconds: limit.window_seconds,
                })
            }),
            retry_attempts: self.retry_attempts,
            backup_channel_id: self.backup_channel_id.present().copied(),
        }
    }
}

/// The channels another one may fall back to: every channel but itself.
async fn backup_options(channel_id: Option<Uuid>) -> laravel::Result<Vec<Value>> {
    Ok(NotificationChannel::query()
        .order_by(NotificationChannel::name.asc())
        .order_by(NotificationChannel::id.asc())
        .get()
        .await?
        .into_iter()
        .filter(|channel| Some(channel.id) != channel_id)
        .map(|channel| json!({ "id": channel.id, "name": channel.name, "kind": channel.kind }))
        .collect())
}

// The edit form is the one place that sends a channel's secrets back to the browser, so they can be changed...
fn form_values(channel: &NotificationChannel) -> Value {
    let mut values = json!({
        "id": channel.id,
        "name": channel.name,
        "kind": channel.kind,
        "enabled": channel.enabled,
        "rate_limit": channel.rate_limit(),
        "retry_attempts": channel.retry_attempts,
        "backup_channel_id": channel.backup_channel_id,
    });

    if let (Some(values), Ok(Value::Object(mut config))) =
        (values.as_object_mut(), serde_json::to_value(&*channel.config))
    {
        config.remove("type");
        values.extend(config);
    }

    values
}
