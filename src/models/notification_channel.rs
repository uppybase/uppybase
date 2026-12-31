use laravel::crypt::Encrypted;
use laravel::db;
use laravel::model::{Faker, IntoCreate, create, factory, model};
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

use crate::models::ManagedBy;

#[model]
pub struct NotificationChannel {
    pub id: Uuid,
    pub name: String,
    pub kind: ChannelKind,
    /// Holds webhook URLs and bot tokens, so it is encrypted at rest and never serialized.
    #[serde(skip)]
    pub config: Encrypted<ChannelConfig>,
    #[default]
    pub enabled: bool,
    /// How many alerts the channel takes per window before further ones are held; `None` holds nothing back.
    #[default]
    #[serde(skip)]
    pub rate_limit_count: Option<i32>,
    #[default]
    #[serde(skip)]
    pub rate_limit_window_seconds: i32,
    /// How often one alert is tried before it counts as failed.
    #[default]
    pub retry_attempts: i16,
    /// Where an alert goes when this channel could not deliver it after every attempt.
    pub backup_channel_id: Option<Uuid>,
    /// What scripts and tools find this record by, unique among its kind; `None` for one made by hand.
    #[serde(skip)]
    pub key: Option<String>,
    #[serde(skip)]
    pub managed_by: Option<ManagedBy>,
    /// When a configuration that no longer names this channel switched it off; `None` once anyone or anything else decides
    /// whether it is off.
    #[serde(skip)]
    pub pruned_at: Option<Timestamp>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum ChannelKind {
    Email,
    Slack,
    Discord,
    Telegram,
    Teams,
    Ntfy,
    Pagerduty,
    Webhook,
    Gotify,
    Mattermost,
    GoogleChat,
    Pushover,
    Matrix,
    Apprise,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, db::Json)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ChannelConfig {
    Email {
        to: String,
    },
    Slack {
        webhook_url: String,
    },
    Discord {
        webhook_url: String,
    },
    Telegram {
        bot_token: String,
        chat_id: String,
    },
    Teams {
        webhook_url: String,
    },
    /// `url` is the ntfy server, such as `https://ntfy.sh`.
    Ntfy {
        url: String,
        topic: String,
        #[serde(default)]
        access_token: Option<String>,
    },
    Pagerduty {
        routing_key: String,
    },
    Webhook {
        url: String,
    },
    /// `url` is the Gotify server; `access_token` is the token of an application on it.
    Gotify {
        url: String,
        access_token: String,
    },
    Mattermost {
        webhook_url: String,
    },
    GoogleChat {
        webhook_url: String,
    },
    /// `access_token` is the token of an application, `user_key` that of a user or group.
    Pushover {
        access_token: String,
        user_key: String,
        #[serde(default)]
        device: Option<String>,
        /// Whether an outage keeps sounding until someone confirms it.
        #[serde(default)]
        emergency: bool,
    },
    Matrix {
        homeserver: String,
        room_id: String,
        access_token: String,
    },
    /// `url` is someone's own Apprise server, which keeps the addresses to notify under `config_key`.
    Apprise {
        url: String,
        config_key: String,
        #[serde(default)]
        tags: Option<String>,
        #[serde(default)]
        username: Option<String>,
        #[serde(default)]
        password: Option<String>,
    },
}

/// At most `count` alerts per `window_seconds` on one channel.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct RateLimit {
    pub count: i32,
    pub window_seconds: i32,
}

impl NotificationChannel {
    /// The channel as the pages list it: everything but its destination, with the limit as one value.
    pub fn listing(&self) -> serde_json::Value {
        let mut listing = serde_json::json!(self);
        listing["rate_limit"] = serde_json::json!(self.rate_limit());

        listing
    }

    pub fn rate_limit(&self) -> Option<RateLimit> {
        self.rate_limit_count.map(|count| RateLimit {
            count,
            window_seconds: self.rate_limit_window_seconds,
        })
    }
}

impl ChannelConfig {
    pub fn kind(&self) -> ChannelKind {
        match self {
            ChannelConfig::Email { .. } => ChannelKind::Email,
            ChannelConfig::Slack { .. } => ChannelKind::Slack,
            ChannelConfig::Discord { .. } => ChannelKind::Discord,
            ChannelConfig::Telegram { .. } => ChannelKind::Telegram,
            ChannelConfig::Teams { .. } => ChannelKind::Teams,
            ChannelConfig::Ntfy { .. } => ChannelKind::Ntfy,
            ChannelConfig::Pagerduty { .. } => ChannelKind::Pagerduty,
            ChannelConfig::Webhook { .. } => ChannelKind::Webhook,
            ChannelConfig::Gotify { .. } => ChannelKind::Gotify,
            ChannelConfig::Mattermost { .. } => ChannelKind::Mattermost,
            ChannelConfig::GoogleChat { .. } => ChannelKind::GoogleChat,
            ChannelConfig::Pushover { .. } => ChannelKind::Pushover,
            ChannelConfig::Matrix { .. } => ChannelKind::Matrix,
            ChannelConfig::Apprise { .. } => ChannelKind::Apprise,
        }
    }
}

#[factory(NotificationChannel)]
pub struct NotificationChannelFactory;

impl NotificationChannelFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<NotificationChannel> {
        let config = ChannelConfig::Webhook {
            url: "https://hooks.example.com/alerts".into(),
        };

        create!(NotificationChannel {
            name: fake.name(),
            kind: config.kind(),
            config,
        })
    }

    pub fn sending_to(self, config: ChannelConfig) -> Self {
        self.state(move |channel, _| channel.kind(config.kind()).config(config.clone()))
    }

    pub fn disabled(self) -> Self {
        self.state(|channel, _| channel.enabled(false))
    }
}
