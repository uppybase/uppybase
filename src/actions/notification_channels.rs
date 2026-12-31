use laravel::db;
use laravel::model::{create, update};
use laravel::str::Uuid;
use laravel::validation::invalid;

use crate::actions::identity::{self, Identity, Saved, differing, differing_parts};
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
    /// Whether secrets that `destination` leaves out are kept instead of missing.
    pub keeps_secrets: bool,
    pub identity: Identity,
}

/// What a new channel is limited to unless told otherwise: 30 alerts per 10 minutes, 3 attempts each.
const STANDARD_LIMIT: RateLimit = RateLimit {
    count: 30,
    window_seconds: 600,
};
const STANDARD_ATTEMPTS: i16 = 3;

/// The server a topic is on when none is given.
const NTFY: &str = "https://ntfy.sh";

/// Where a channel delivers. Which fields count depends on the channel's kind.
#[derive(Default)]
pub struct Destination {
    pub to: Option<String>,
    pub webhook_url: Option<String>,
    pub url: Option<String>,
    pub bot_token: Option<String>,
    pub chat_id: Option<String>,
    pub topic: Option<String>,
    /// `Some(None)` says there is none, where `None` says nothing about it.
    pub access_token: Option<Option<String>>,
    pub routing_key: Option<String>,
    pub user_key: Option<String>,
    pub device: Option<String>,
    pub emergency: Option<bool>,
    pub homeserver: Option<String>,
    pub room_id: Option<String>,
    pub config_key: Option<String>,
    pub tags: Option<String>,
    pub username: Option<String>,
    /// `Some(None)` says there is none, where `None` says nothing about it.
    pub password: Option<Option<String>>,
}

pub async fn create(settings: ChannelSettings) -> laravel::Result<NotificationChannel> {
    let key = settings.identity.asked();
    let created = db::transaction(async |_| {
        settings.identity.claim::<NotificationChannel>(None).await?;

        Box::pin(insert(settings)).await
    })
    .await;

    identity::or_taken::<NotificationChannel, _>(created, key.as_deref()).await
}

pub async fn update(
    channel: NotificationChannel,
    settings: ChannelSettings,
) -> laravel::Result<Saved<NotificationChannel>> {
    let key = settings.identity.asked();
    let saved = db::transaction(async |_| Box::pin(change(channel.id, settings)).await).await;

    identity::or_taken::<NotificationChannel, _>(saved, key.as_deref()).await
}

/// Updates the channel with this key, or creates it when there is none.
pub async fn put(key: &str, settings: ChannelSettings) -> laravel::Result<Saved<NotificationChannel>> {
    let saved = db::transaction(async |_| match identity::reserve::<NotificationChannel>(key).await? {
        Some(id) => Box::pin(change(id, settings)).await,
        None => Ok(Saved::Created(Box::pin(insert(settings)).await?)),
    })
    .await;

    identity::or_taken::<NotificationChannel, _>(saved, Some(key)).await
}

async fn insert(settings: ChannelSettings) -> laravel::Result<NotificationChannel> {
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
        key: settings.identity.key_or(None),
        managed_by: settings.identity.managed_by_or(None),
    })
    .await
}

async fn change(id: Uuid, settings: ChannelSettings) -> laravel::Result<Saved<NotificationChannel>> {
    identity::hold::<NotificationChannel>(id).await?;
    let mut channel = NotificationChannel::find_or_fail(id).await?;
    settings
        .identity
        .claim::<NotificationChannel>(channel.key.as_ref())
        .await?;

    let stored = channel.clone();
    let config = match settings.destination {
        None if settings.kind == channel.kind => (*channel.config).clone(),
        Some(destination) if settings.keeps_secrets => destination
            .keeping_secrets_of(&channel.config, settings.kind)?
            .config(settings.kind)?,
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
        key: settings.identity.key_or(channel.key.as_ref()),
        managed_by: settings.identity.managed_by_or(channel.managed_by.as_ref()),
    })
    .await?;
    let mut changed = differing!(
        stored,
        channel,
        [
            name,
            enabled,
            rate_limit_count,
            rate_limit_window_seconds,
            retry_attempts,
            backup_channel_id,
            key,
            managed_by,
        ]
    );
    changed.extend(differing_parts(&*stored.config, &*channel.config)?);

    Ok(Saved::changed(channel, changed))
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

/// A server's address without what people sometimes hide in one: a login, a query string or a fragment.
pub fn without_credentials(url: &str) -> String {
    let address = url.split(['?', '#']).next().unwrap_or_default();
    let Some((scheme, rest)) = address.split_once("://") else {
        return host(url);
    };
    let path = rest.find('/').map_or("", |start| &rest[start..]);

    format!("{scheme}://{}{path}", host(url))
}

// Paths and query strings of webhook URLs carry their tokens, and so can credentials before an `@`...
pub fn host(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();

    authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host)
        .to_string()
}

fn with_credentials_of(stored: &str, sent: String) -> String {
    match sent == without_credentials(stored) {
        true => stored.to_owned(),
        false => sent,
    }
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

    /// Fills in the stored secrets that these fields leave out. They only go where they went before: with another
    /// server or username they have to be sent again, or whoever may edit a channel could have them sent to themselves.
    fn keeping_secrets_of(mut self, stored: &ChannelConfig, kind: ChannelKind) -> laravel::Result<Self> {
        if stored.kind() != kind {
            return Ok(self);
        }

        // An address that comes back the way the API shows it is the stored one, with the login it hides...
        match stored {
            ChannelConfig::Ntfy { url, .. }
            | ChannelConfig::Gotify { url, .. }
            | ChannelConfig::Apprise { url, .. } => {
                self.url = self.url.map(|sent| with_credentials_of(url, sent));
            }
            ChannelConfig::Matrix { homeserver, .. } => {
                self.homeserver = self.homeserver.map(|sent| with_credentials_of(homeserver, sent));
            }
            _ => {}
        }

        match stored {
            ChannelConfig::Telegram { bot_token, .. } => {
                self.bot_token.get_or_insert_with(|| bot_token.clone());
            }
            ChannelConfig::Pushover {
                access_token, user_key, ..
            } => {
                self.access_token.get_or_insert_with(|| Some(access_token.clone()));
                self.user_key.get_or_insert_with(|| user_key.clone());
            }
            ChannelConfig::Ntfy {
                url,
                access_token: Some(access_token),
                ..
            } if self.access_token.is_none() => {
                if self.url.as_deref().unwrap_or(NTFY) != url {
                    invalid!(access_token => "Send the access token again when the server changes, or null for none.");
                }
                self.access_token = Some(Some(access_token.clone()));
            }
            ChannelConfig::Gotify { url, access_token } if self.access_token.is_none() => {
                if self.url.as_ref().is_some_and(|sent| sent != url) {
                    invalid!(access_token => "Send the app token again when the server changes.");
                }
                self.access_token = Some(Some(access_token.clone()));
            }
            ChannelConfig::Matrix {
                homeserver,
                access_token,
                ..
            } if self.access_token.is_none() => {
                if self.homeserver.as_ref().is_some_and(|sent| sent != homeserver) {
                    invalid!(access_token => "Send the access token again when the homeserver changes.");
                }
                self.access_token = Some(Some(access_token.clone()));
            }
            ChannelConfig::Apprise {
                url,
                config_key,
                username,
                password,
                ..
            } => {
                let is_same_server = self.url.as_ref().is_none_or(|sent| sent == url);

                if self.config_key.is_none() {
                    if !is_same_server {
                        invalid!(config_key => "Send the configuration key again when the server changes.");
                    }
                    self.config_key = Some(config_key.clone());
                }
                if self.password.is_none() && password.is_some() {
                    if !is_same_server || self.username != *username {
                        invalid!(password => "Send the password again when the server or username changes, or null for none.");
                    }
                    self.password = Some(password.clone());
                }
            }
            _ => {}
        }

        Ok(self)
    }

    fn config(self, kind: ChannelKind) -> laravel::Result<ChannelConfig> {
        let access_token = self.access_token.clone().flatten();
        let password = self.password.clone().flatten();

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
                    url: self.url.unwrap_or_else(|| NTFY.into()),
                    topic,
                    access_token,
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
                let Some(access_token) = access_token else {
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
                let Some(access_token) = access_token else {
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
                let Some(access_token) = access_token else {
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
                if self.username.is_some() && password.is_none() {
                    invalid!(password => "The password field is required with a username.");
                }

                ChannelConfig::Apprise {
                    url,
                    config_key,
                    tags: self.tags,
                    username: self.username,
                    password,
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
