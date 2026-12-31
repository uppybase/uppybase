use laravel::db;
use laravel::model::{create, update};
use laravel::str::Uuid;
use laravel::validation::invalid;

use serde_json::{Value, json};

use crate::actions::changes::{self, Change};
use crate::actions::identity::{self, Identity, Saved};
use crate::models::{ChannelConfig, ChannelKind, ManagedBy, NotificationChannel, RateLimit};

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
pub const STANDARD_LIMIT: RateLimit = RateLimit {
    count: 30,
    window_seconds: 600,
};
pub const STANDARD_ATTEMPTS: i16 = 3;

/// The server a topic is on when none is given.
pub const NTFY: &str = "https://ntfy.sh";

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
    let wanted = settings.wanted(None)?;
    ensure_backup_fits(None, wanted.backup_channel_id).await?;

    add(laravel::str::uuid7(), wanted).await
}

async fn change(id: Uuid, settings: ChannelSettings) -> laravel::Result<Saved<NotificationChannel>> {
    identity::hold::<NotificationChannel>(id).await?;
    let mut channel = NotificationChannel::find_or_fail(id).await?;
    settings
        .identity
        .claim::<NotificationChannel>(channel.key.as_ref())
        .await?;

    let enabled = settings.enabled;
    let wanted = settings.wanted(Some(&channel))?;
    ensure_backup_fits(Some(channel.id), wanted.backup_channel_id).await?;
    let mut changed = changes::logged(&compare(&channel, &wanted, &|id| id.to_string()));

    if enabled.is_some_and(|enabled| enabled != channel.enabled) {
        changed.push("enabled".to_owned());
    }
    write(&mut channel, wanted).await?;
    if let Some(enabled) = enabled {
        switch(&mut channel, enabled).await?;
    }

    Ok(Saved::changed(channel, changed))
}

/// Everything about a channel, with what its settings leave out filled in.
pub struct Wanted {
    pub name: String,
    pub kind: ChannelKind,
    pub config: ChannelConfig,
    pub rate_limit: Option<RateLimit>,
    pub retry_attempts: i16,
    pub backup_channel_id: Option<Uuid>,
    /// Only for a new channel: `switch` is what turns one on or off.
    pub enabled: bool,
    pub key: Option<String>,
    pub managed_by: Option<ManagedBy>,
}

impl ChannelSettings {
    /// What the channel becomes with these settings.
    pub fn wanted(self, stored: Option<&NotificationChannel>) -> laravel::Result<Wanted> {
        let config = match (self.destination, stored) {
            (None, Some(stored)) if self.kind == stored.kind => (*stored.config).clone(),
            (Some(destination), Some(stored)) if self.keeps_secrets => destination
                .keeping_secrets_of(&stored.config, self.kind)?
                .config(self.kind)?,
            (destination, _) => destination.unwrap_or_default().config(self.kind)?,
        };

        Ok(Wanted {
            name: self.name,
            kind: self.kind,
            config,
            rate_limit: self
                .rate_limit
                .unwrap_or_else(|| stored.map_or(Some(STANDARD_LIMIT), NotificationChannel::rate_limit)),
            retry_attempts: self
                .retry_attempts
                .unwrap_or_else(|| stored.map_or(STANDARD_ATTEMPTS, |stored| stored.retry_attempts)),
            backup_channel_id: self
                .backup_channel_id
                .unwrap_or_else(|| stored.and_then(|stored| stored.backup_channel_id)),
            enabled: self
                .enabled
                .unwrap_or_else(|| stored.is_none_or(|stored| stored.enabled)),
            key: self.identity.key_or(stored.and_then(|stored| stored.key.as_ref())),
            managed_by: self
                .identity
                .managed_by_or(stored.and_then(|stored| stored.managed_by.as_ref())),
        })
    }
}

/// The fields in which the channel differs, with a backup by the name `name_of` gives it. Whether it is on is not among
/// them.
pub fn compare(stored: &NotificationChannel, wanted: &Wanted, name_of: &dyn Fn(Uuid) -> String) -> Vec<Change> {
    let mut changes = Vec::new();
    macro_rules! compare_fields {
        ($($field:literal: $from:expr, $to:expr;)+) => {
            $(if $from != $to {
                changes.push(Change::new($field, &$from, &$to));
            })+
        };
    }
    compare_fields! {
        "name": stored.name, wanted.name;
        "kind": stored.kind, wanted.kind;
        "rate_limit": stored.rate_limit(), wanted.rate_limit;
        "retry_attempts": stored.retry_attempts, wanted.retry_attempts;
        "backup_channel": stored.backup_channel_id.map(name_of), wanted.backup_channel_id.map(name_of);
        "key": stored.key, wanted.key;
        "managed_by": stored.managed_by, wanted.managed_by;
    }
    let known = (stored.kind == wanted.kind).then(|| parts(&stored.config));
    changes.extend(compare_parts(&known.unwrap_or_default(), &parts(&wanted.config)));

    changes
}

/// One field of where a channel delivers: what may be shown of it, and all of it when some of that may not.
pub struct Part {
    pub field: &'static str,
    /// Whether anything of it is ever shown.
    pub is_open: bool,
    pub shown: Value,
    pub secret: Option<String>,
}

/// The fields of a destination, as every answer shows them.
pub fn parts(config: &ChannelConfig) -> Vec<Part> {
    let open = |field, value: Value| Part {
        field,
        is_open: true,
        shown: value,
        secret: None,
    };
    let secret = |field, value: &String| Part {
        field,
        is_open: false,
        shown: Value::Null,
        secret: Some(value.clone()),
    };
    let maybe = |field, value: &Option<String>| Part {
        field,
        is_open: false,
        shown: Value::Null,
        secret: value.clone(),
    };
    let server = |field, url: &String| {
        let shown = without_credentials(url);

        Part {
            field,
            is_open: true,
            secret: (shown != *url).then(|| url.clone()),
            shown: json!(shown),
        }
    };

    match config {
        ChannelConfig::Email { to } => vec![open("to", json!(to))],
        ChannelConfig::Slack { webhook_url }
        | ChannelConfig::Discord { webhook_url }
        | ChannelConfig::Teams { webhook_url }
        | ChannelConfig::Mattermost { webhook_url }
        | ChannelConfig::GoogleChat { webhook_url } => vec![secret("webhook_url", webhook_url)],
        ChannelConfig::Webhook { url } => vec![secret("url", url)],
        ChannelConfig::Telegram { bot_token, chat_id } => {
            vec![open("chat_id", json!(chat_id)), secret("bot_token", bot_token)]
        }
        ChannelConfig::Ntfy {
            url,
            topic,
            access_token,
        } => vec![
            server("url", url),
            open("topic", json!(topic)),
            maybe("access_token", access_token),
        ],
        ChannelConfig::Pagerduty { routing_key } => vec![secret("routing_key", routing_key)],
        ChannelConfig::Gotify { url, access_token } => vec![server("url", url), secret("access_token", access_token)],
        ChannelConfig::Pushover {
            access_token,
            user_key,
            device,
            emergency,
        } => vec![
            open("device", json!(device)),
            open("emergency", json!(emergency)),
            secret("access_token", access_token),
            secret("user_key", user_key),
        ],
        ChannelConfig::Matrix {
            homeserver,
            room_id,
            access_token,
        } => vec![
            server("homeserver", homeserver),
            open("room_id", json!(room_id)),
            secret("access_token", access_token),
        ],
        ChannelConfig::Apprise {
            url,
            config_key,
            tags,
            username,
            password,
        } => vec![
            server("url", url),
            open("tags", json!(tags)),
            open("username", json!(username)),
            secret("config_key", config_key),
            maybe("password", password),
        ],
    }
}

/// What differs between two destinations of the same kind, or all there is to a new one when nothing is known.
pub fn compare_parts(before: &[Part], after: &[Part]) -> Vec<Change> {
    let differing = |part: &Part| {
        let known = before.iter().find(|known| known.field == part.field);
        let shown = known.map_or(&Value::Null, |known| &known.shown);
        let secret = known.and_then(|known| known.secret.as_ref());

        if *shown != part.shown {
            return Some(Change::new(part.field, shown, &part.shown));
        }

        (secret != part.secret.as_ref()).then(|| Change::secret(part.field))
    };

    after.iter().filter_map(differing).collect()
}

pub async fn add(id: Uuid, wanted: Wanted) -> laravel::Result<NotificationChannel> {
    let window = wanted.rate_limit.unwrap_or(STANDARD_LIMIT).window_seconds;

    create!(NotificationChannel {
        id,
        name: wanted.name,
        kind: wanted.kind,
        config: wanted.config,
        enabled: wanted.enabled,
        rate_limit_count: wanted.rate_limit.map(|limit| limit.count),
        rate_limit_window_seconds: window,
        retry_attempts: wanted.retry_attempts,
        backup_channel_id: wanted.backup_channel_id,
        key: wanted.key,
        managed_by: wanted.managed_by,
    })
    .await
}

/// Saves everything but whether the channel is on.
pub async fn write(channel: &mut NotificationChannel, wanted: Wanted) -> laravel::Result<()> {
    let window = match wanted.rate_limit {
        Some(limit) => limit.window_seconds,
        None => channel.rate_limit_window_seconds,
    };

    // Encrypting the same destination again would make it look like a change...
    if *channel.config != wanted.config {
        update!(channel { config: wanted.config }).await?;
    }

    update!(channel {
        name: wanted.name,
        kind: wanted.kind,
        rate_limit_count: wanted.rate_limit.map(|limit| limit.count),
        rate_limit_window_seconds: window,
        retry_attempts: wanted.retry_attempts,
        backup_channel_id: wanted.backup_channel_id,
        key: wanted.key,
        managed_by: wanted.managed_by,
    })
    .await
}

pub async fn back_up(channel: &mut NotificationChannel, backup_channel_id: Uuid) -> laravel::Result<()> {
    update!(channel {
        backup_channel_id: Some(backup_channel_id)
    })
    .await
}

/// Turns the channel on or off. Whoever does decides so from now on, also when a configuration had turned it off.
pub async fn switch(channel: &mut NotificationChannel, enabled: bool) -> laravel::Result<()> {
    update!(channel {
        enabled,
        pruned_at: None
    })
    .await
}

/// Turns off channels that a configuration no longer names, and remembers that this is why.
pub async fn prune(ids: &[Uuid]) -> laravel::Result<()> {
    update!(NotificationChannel::query().filter(NotificationChannel::id.is_in(ids) & NotificationChannel::enabled.eq(true)) {
        enabled: false,
        pruned_at: laravel::now(),
    })
    .await?;

    Ok(())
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
    pub fn keeping_secrets_of(mut self, stored: &ChannelConfig, kind: ChannelKind) -> laravel::Result<Self> {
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
