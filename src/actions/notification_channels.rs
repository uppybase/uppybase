use laravel::model::{create, update};
use laravel::str::Uuid;
use laravel::validation::invalid;

use crate::models::{ChannelConfig, ChannelKind, NotificationChannel, RateLimit};

/// Everything a person or API client chooses about a channel.
pub struct ChannelSettings {
    pub name: String,
    pub kind: ChannelKind,
    /// `None` enables a new channel and keeps an existing channel as it is.
    pub enabled: Option<bool>,
    /// `None` keeps an existing channel's destination, so its secrets need not be sent again.
    pub destination: Option<Destination>,
    /// `None` gives a new channel the standard limit and keeps an existing channel's; `Some(None)` turns it off.
    pub rate_limit: Option<Option<RateLimit>>,
    /// `None` gives a new channel the standard number of attempts and keeps an existing channel's.
    pub retry_attempts: Option<i16>,
    /// `None` keeps an existing channel's backup; `Some(None)` takes it away.
    pub backup_channel_id: Option<Option<Uuid>>,
}

/// What a new channel is limited to unless told otherwise: 30 alerts per 10 minutes, 3 attempts each.
const STANDARD_LIMIT: RateLimit = RateLimit {
    count: 30,
    window_seconds: 600,
};
const STANDARD_ATTEMPTS: i16 = 3;

/// Where a channel delivers. Which fields count depends on the channel's kind.
#[derive(Default)]
pub struct Destination {
    pub to: Option<String>,
    pub webhook_url: Option<String>,
    pub url: Option<String>,
    pub bot_token: Option<String>,
    pub chat_id: Option<String>,
    pub topic: Option<String>,
    pub access_token: Option<String>,
    pub routing_key: Option<String>,
    pub user_key: Option<String>,
    pub device: Option<String>,
    pub emergency: Option<bool>,
    pub homeserver: Option<String>,
    pub room_id: Option<String>,
    pub config_key: Option<String>,
    pub tags: Option<String>,
    pub username: Option<String>,
    pub password: Option<String>,
}

pub async fn create(settings: ChannelSettings) -> laravel::Result<NotificationChannel> {
    let config = settings.destination.unwrap_or_default().config(settings.kind)?;

    let limit = settings.rate_limit.unwrap_or(Some(STANDARD_LIMIT));
    let backup_channel_id = settings.backup_channel_id.flatten();
    ensure_backup_fits(None, backup_channel_id).await?;

    create!(NotificationChannel {
        name: settings.name,
        kind: settings.kind,
        config,
        enabled: settings.enabled.unwrap_or(true),
        rate_limit_count: limit.map(|limit| limit.count),
        rate_limit_window_seconds: limit.map_or(STANDARD_LIMIT.window_seconds, |limit| limit.window_seconds),
        retry_attempts: settings.retry_attempts.unwrap_or(STANDARD_ATTEMPTS),
        backup_channel_id,
    })
    .await
}

pub async fn update(
    mut channel: NotificationChannel,
    settings: ChannelSettings,
) -> laravel::Result<NotificationChannel> {
    let config = match settings.destination {
        None if settings.kind == channel.kind => (*channel.config).clone(),
        destination => destination.unwrap_or_default().config(settings.kind)?,
    };
    let enabled = settings.enabled.unwrap_or(channel.enabled);
    let limit = settings.rate_limit.unwrap_or_else(|| channel.rate_limit());
    let window = limit.map_or(channel.rate_limit_window_seconds, |limit| limit.window_seconds);
    let retry_attempts = settings.retry_attempts.unwrap_or(channel.retry_attempts);
    let backup_channel_id = settings.backup_channel_id.unwrap_or(channel.backup_channel_id);
    ensure_backup_fits(Some(channel.id), backup_channel_id).await?;

    update!(channel {
        name: settings.name,
        kind: settings.kind,
        config,
        enabled,
        rate_limit_count: limit.map(|limit| limit.count),
        rate_limit_window_seconds: window,
        retry_attempts,
        backup_channel_id,
    })
    .await?;

    Ok(channel)
}

/// A backup must be another channel that exists, and must not lead back to the channel through the
/// backups of its own: a loop like that says nothing sensible about where a failed alert goes.
async fn ensure_backup_fits(channel_id: Option<Uuid>, backup_id: Option<Uuid>) -> laravel::Result<()> {
    let Some(backup_id) = backup_id else {
        return Ok(());
    };

    if Some(backup_id) == channel_id {
        invalid!(backup_channel_id => "A channel cannot be its own backup.");
    }

    let mut next = Some(backup_id);
    let mut seen = Vec::new();
    while let Some(id) = next.filter(|id| !seen.contains(id)) {
        let Some(channel) = NotificationChannel::find(id).await? else {
            if id == backup_id {
                invalid!(backup_channel_id => "The selected backup channel does not exist.");
            }
            break;
        };

        if channel_id.is_some() && channel.backup_channel_id == channel_id {
            invalid!(backup_channel_id => format!("{} already uses this channel as its backup.", channel.name));
        }

        seen.push(id);
        next = channel.backup_channel_id;
    }

    Ok(())
}

impl Destination {
    /// Whether none of the fields that count for this kind of channel were given.
    pub fn is_empty_for(&self, kind: ChannelKind) -> bool {
        match kind {
            ChannelKind::Email => self.to.is_none(),
            ChannelKind::Slack
            | ChannelKind::Discord
            | ChannelKind::Teams
            | ChannelKind::Mattermost
            | ChannelKind::GoogleChat => self.webhook_url.is_none(),
            ChannelKind::Telegram => self.bot_token.is_none() && self.chat_id.is_none(),
            ChannelKind::Ntfy => self.url.is_none() && self.topic.is_none() && self.access_token.is_none(),
            ChannelKind::Pagerduty => self.routing_key.is_none(),
            ChannelKind::Webhook => self.url.is_none(),
            ChannelKind::Gotify => self.url.is_none() && self.access_token.is_none(),
            ChannelKind::Pushover => {
                self.access_token.is_none()
                    && self.user_key.is_none()
                    && self.device.is_none()
                    && self.emergency.is_none()
            }
            ChannelKind::Apprise => {
                self.url.is_none()
                    && self.config_key.is_none()
                    && self.tags.is_none()
                    && self.username.is_none()
                    && self.password.is_none()
            }
            ChannelKind::Matrix => self.homeserver.is_none() && self.room_id.is_none() && self.access_token.is_none(),
        }
    }

    fn config(self, kind: ChannelKind) -> laravel::Result<ChannelConfig> {
        let config = match kind {
            ChannelKind::Email => {
                let Some(to) = self.to else {
                    invalid!(to => "The email address field is required.");
                };

                ChannelConfig::Email { to }
            }
            ChannelKind::Slack => ChannelConfig::Slack {
                webhook_url: self.required_webhook_url()?,
            },
            ChannelKind::Discord => ChannelConfig::Discord {
                webhook_url: self.required_webhook_url()?,
            },
            ChannelKind::Telegram => {
                let Some(bot_token) = self.bot_token else {
                    invalid!(bot_token => "The bot token field is required.");
                };
                let Some(chat_id) = self.chat_id else {
                    invalid!(chat_id => "The chat ID field is required.");
                };

                ChannelConfig::Telegram { bot_token, chat_id }
            }
            ChannelKind::Teams => ChannelConfig::Teams {
                webhook_url: self.required_webhook_url()?,
            },
            ChannelKind::Ntfy => {
                let Some(topic) = self.topic else {
                    invalid!(topic => "The topic field is required.");
                };

                ChannelConfig::Ntfy {
                    url: self.url.unwrap_or_else(|| "https://ntfy.sh".into()),
                    topic,
                    access_token: self.access_token,
                }
            }
            ChannelKind::Pagerduty => {
                let Some(routing_key) = self.routing_key else {
                    invalid!(routing_key => "The integration key field is required.");
                };

                ChannelConfig::Pagerduty { routing_key }
            }
            ChannelKind::Webhook => {
                let Some(url) = self.url else {
                    invalid!(url => "The URL field is required.");
                };

                ChannelConfig::Webhook { url }
            }
            ChannelKind::Gotify => {
                let Some(url) = self.url else {
                    invalid!(url => "The server field is required.");
                };
                let Some(access_token) = self.access_token else {
                    invalid!(access_token => "The app token field is required.");
                };

                ChannelConfig::Gotify { url, access_token }
            }
            ChannelKind::Mattermost => ChannelConfig::Mattermost {
                webhook_url: self.required_webhook_url()?,
            },
            ChannelKind::GoogleChat => {
                let webhook_url = self.required_webhook_url()?;
                if !webhook_url.starts_with("https://chat.googleapis.com/") {
                    invalid!(webhook_url => "A Google Chat webhook URL starts with https://chat.googleapis.com/.");
                }

                ChannelConfig::GoogleChat { webhook_url }
            }
            ChannelKind::Pushover => {
                let Some(access_token) = self.access_token else {
                    invalid!(access_token => "The app token field is required.");
                };
                let Some(user_key) = self.user_key else {
                    invalid!(user_key => "The user or group key field is required.");
                };
                if !is_pushover_key(&access_token) {
                    invalid!(access_token => "A Pushover app token is 30 letters and digits.");
                }
                if !is_pushover_key(&user_key) {
                    invalid!(user_key => "A Pushover key is 30 letters and digits.");
                }

                ChannelConfig::Pushover {
                    access_token,
                    user_key,
                    device: self.device,
                    emergency: self.emergency.unwrap_or(false),
                }
            }
            ChannelKind::Matrix => {
                let Some(homeserver) = self.homeserver else {
                    invalid!(homeserver => "The homeserver field is required.");
                };
                let Some(room_id) = self.room_id else {
                    invalid!(room_id => "The room ID field is required.");
                };
                let Some(access_token) = self.access_token else {
                    invalid!(access_token => "The access token field is required.");
                };
                // Newer rooms have an ID without a server name, so nothing is asked of what follows the sign...
                if !room_id.starts_with('!') {
                    invalid!(room_id => "A room ID starts with an exclamation mark. An address such as #ops:example.com does not work here: find the ID in the room's settings, under Advanced.");
                }

                ChannelConfig::Matrix {
                    homeserver,
                    room_id,
                    access_token,
                }
            }
            ChannelKind::Apprise => {
                let Some(url) = self.url else {
                    invalid!(url => "The server field is required.");
                };
                let Some(config_key) = self.config_key else {
                    invalid!(config_key => "The configuration key field is required.");
                };
                if self.username.is_some() && self.password.is_none() {
                    invalid!(password => "The password field is required with a username.");
                }

                ChannelConfig::Apprise {
                    url,
                    config_key,
                    tags: self.tags,
                    username: self.username,
                    password: self.password,
                }
            }
        };

        Ok(config)
    }

    fn required_webhook_url(self) -> laravel::Result<String> {
        match self.webhook_url {
            Some(url) => Ok(url),
            None => invalid!(webhook_url => "The webhook URL field is required."),
        }
    }
}

fn is_pushover_key(key: &str) -> bool {
    key.len() == 30 && key.bytes().all(|byte| byte.is_ascii_alphanumeric())
}

/// The email channels an alert has no way around when mail itself fails: no backup that is turned on, or one that
/// needs mail as well.
pub async fn mail_without_a_way_around() -> laravel::Result<Vec<NotificationChannel>> {
    let channels = NotificationChannel::query()
        .filter(NotificationChannel::enabled.eq(true))
        .order_by(NotificationChannel::name.asc())
        .get()
        .await?;
    let ways_around: Vec<Uuid> = channels
        .iter()
        .filter(|channel| channel.kind != ChannelKind::Email)
        .map(|channel| channel.id)
        .collect();

    Ok(channels
        .into_iter()
        .filter(|channel| channel.kind == ChannelKind::Email)
        .filter(|channel| !channel.backup_channel_id.is_some_and(|id| ways_around.contains(&id)))
        .collect())
}
