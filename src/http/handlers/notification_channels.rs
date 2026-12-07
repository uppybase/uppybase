use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use serde_json::{Value, json};

use crate::actions::logs::{self, Event};
use crate::actions::notification_channels::{self as channel_actions, ChannelSettings, Destination};
use crate::http::toast;
use crate::models::{ChannelKind, NotificationChannel};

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
    access_token: Option<String>,
    #[validate(max_length(255))]
    routing_key: Option<String>,
}

pub async fn index() -> laravel::Result<Page> {
    let channels = NotificationChannel::query()
        .order_by(NotificationChannel::name.asc())
        .order_by(NotificationChannel::id.asc())
        .get()
        .await?;

    Ok(inertia::render("notifications/Index", props! { channels }))
}

pub async fn create() -> Page {
    inertia::render(
        "notifications/Create",
        props! { channel => json!({ "name": "", "kind": "slack", "enabled": true }) },
    )
}

pub async fn store(Valid(form): Valid<ChannelForm>) -> laravel::Result<Redirect> {
    let channel = channel_actions::create(form.settings()).await?;

    logs::record(Event::ChannelCreated).on(&channel).await?;
    toast::success("channel_created", &channel.name)?;

    Ok(redirect!(index))
}

pub async fn edit(channel: NotificationChannel) -> Page {
    inertia::render("notifications/Edit", props! { channel => form_values(&channel) })
}

pub async fn update(channel: NotificationChannel, Valid(form): Valid<ChannelForm>) -> laravel::Result<Redirect> {
    let channel = channel_actions::update(channel, form.settings()).await?;

    logs::record(Event::ChannelUpdated).on(&channel).await?;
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
                access_token: self.access_token,
                routing_key: self.routing_key,
            }),
        }
    }
}

// The edit form is the one place that sends a channel's secrets back to the browser, so they can be changed...
fn form_values(channel: &NotificationChannel) -> Value {
    let mut values = json!({
        "id": channel.id,
        "name": channel.name,
        "kind": channel.kind,
        "enabled": channel.enabled,
    });

    if let (Some(values), Ok(Value::Object(mut config))) =
        (values.as_object_mut(), serde_json::to_value(&*channel.config))
    {
        config.remove("type");
        values.extend(config);
    }

    values
}
