use laravel::http::client;
use laravel::mail as mailer;
use laravel::prelude::*;
use laravel::str::Uuid;
use serde_json::json;

use crate::actions::alerts::{Alert, Severity};
use crate::actions::logs::{self, Event};
use crate::mail::{self, AlertMail};
use crate::models::{ChannelConfig, NotificationChannel};

const ZERO_WIDTH_SPACE: char = '\u{200B}';

/// More than any alert should say, and well within what chat services take in one message.
const LONG_TEXT: usize = 3_000;

/// Sends an alert to a channel. Every attempt at one delivery passes the same `delivery_id`; a test has none.
pub async fn deliver(channel: &NotificationChannel, alert: &Alert, _delivery_id: Option<Uuid>) -> laravel::Result<()> {
    match &*channel.config {
        ChannelConfig::Email { to } => {
            mailer::to(to)
                .send(AlertMail {
                    sender: mail::sender().await?,
                    alert: alert.clone(),
                })
                .await?;
        }
        ChannelConfig::Slack { webhook_url } => {
            post(webhook_url, json!({ "text": alert.text() })).await?;
        }
        ChannelConfig::Discord { webhook_url } => {
            let color = match alert.severity() {
                Severity::Outage => 0xF8_71_71,
                Severity::Warning => 0xFB_BF_24,
                Severity::Info => 0x34_D3_99,
            };

            post(
                webhook_url,
                json!({
                    "embeds": [{
                        "title": alert.title,
                        "description": alert.body,
                        "url": alert.url,
                        "color": color,
                        "timestamp": alert.occurred_at,
                    }],
                }),
            )
            .await?;
        }
        ChannelConfig::Telegram { bot_token, chat_id } => {
            post(
                &format!("https://api.telegram.org/bot{bot_token}/sendMessage"),
                json!({ "chat_id": chat_id, "text": alert.text() }),
            )
            .await?;
        }
        ChannelConfig::Teams { webhook_url } => post(webhook_url, teams_card(alert)).await?,
        ChannelConfig::Ntfy {
            url,
            topic,
            access_token,
        } => {
            let request = client::post(url).json(json!({
                "topic": topic,
                "title": alert.title,
                "message": alert.body,
                "click": alert.url,
                "priority": match alert.severity() {
                    Severity::Outage => 5,
                    Severity::Warning => 4,
                    Severity::Info => 3,
                },
                "tags": [match alert.severity() {
                    Severity::Outage => "red_circle",
                    Severity::Warning => "warning",
                    Severity::Info => "green_circle",
                }],
            }));
            let request = match access_token {
                Some(token) => request.token(token),
                None => request,
            };

            request.timeout(10.seconds()).ensure_successful().await?;
        }
        ChannelConfig::Pagerduty { routing_key } => {
            post(
                "https://events.pagerduty.com/v2/enqueue",
                pagerduty_event(routing_key, alert),
            )
            .await?;
        }
        ChannelConfig::Webhook { url } => {
            post(
                url,
                json!({
                    "event": alert.event,
                    "title": alert.title,
                    "body": alert.body,
                    "url": alert.url,
                    "monitor": alert.monitor,
                    "service": alert.service,
                    "occurred_at": alert.occurred_at,
                }),
            )
            .await?;
        }
        ChannelConfig::Gotify { url, access_token } => {
            client::post(format!("{}/message", url.trim_end_matches('/')))
                .header("x-gotify-key", access_token)
                .json(gotify_message(alert))
                .timeout(10.seconds())
                .ensure_successful()
                .await?;
        }
        ChannelConfig::Mattermost { webhook_url } => {
            client::post(webhook_url)
                .redact_url()
                .json(mattermost_post(alert))
                .timeout(10.seconds())
                .ensure_successful()
                .await?;
        }
        ChannelConfig::GoogleChat { webhook_url } => {
            client::post(webhook_url)
                .redact_url()
                .query([("messageReplyOption", "REPLY_MESSAGE_FALLBACK_TO_NEW_THREAD")])
                .json(google_chat_message(alert))
                .timeout(10.seconds())
                .ensure_successful()
                .await?;
        }
    }

    Ok(())
}

/// Notes in the log that an alert reached the channel, or with `error` that it never did, and gives
/// that error back as it may be kept: without the channel's secrets.
pub async fn record(
    channel: &NotificationChannel,
    alert: &Alert,
    error: Option<&laravel::Error>,
) -> laravel::Result<Option<String>> {
    let error = error.map(|error| explain(channel, error));
    let event = match error {
        Some(_) => Event::AlertFailed,
        None => Event::AlertSent,
    };
    logs::record(event)
        .by_system()
        .on(channel)
        .with("alert", &alert.event)
        .with("monitor", alert.monitor.as_ref().or(alert.service.as_ref()))
        .with("error", &error)
        .await?;

    Ok(error)
}

/// What an error says, as it may be shown, logged and mailed: without the channel's secrets.
pub fn explain(channel: &NotificationChannel, error: &laravel::Error) -> String {
    secrets(&channel.config)
        .into_iter()
        .filter(|secret| !secret.is_empty())
        .fold(error.to_string(), |message, secret| {
            message.replace(&secret, "[hidden]")
        })
}

fn secrets(config: &ChannelConfig) -> Vec<String> {
    match config {
        ChannelConfig::Email { .. } => vec![],
        ChannelConfig::Slack { webhook_url }
        | ChannelConfig::Discord { webhook_url }
        | ChannelConfig::Teams { webhook_url }
        | ChannelConfig::Mattermost { webhook_url }
        | ChannelConfig::GoogleChat { webhook_url } => secrets_in(webhook_url),
        ChannelConfig::Telegram { bot_token, .. } => vec![bot_token.clone()],
        ChannelConfig::Ntfy { access_token, .. } => access_token.iter().cloned().collect(),
        ChannelConfig::Pagerduty { routing_key } => vec![routing_key.clone()],
        ChannelConfig::Webhook { url } => secrets_in(url),
        ChannelConfig::Gotify { access_token, .. } => vec![access_token.clone()],
    }
}

// An HTTP error names the address without its query, and an answer may quote any part of it. The longest come
// first, and parts too short to be a secret stay, so an error remains readable.
fn secrets_in(url: &str) -> Vec<String> {
    let (address, query) = url.split_once('?').unwrap_or((url, ""));
    let rest = address.split_once("://").map_or(address, |(_, rest)| rest);
    let (authority, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let token = path.trim_end_matches('/').rsplit('/').next();
    let password = authority
        .rsplit_once('@')
        .and_then(|(credentials, _)| credentials.split_once(':'))
        .map(|(_, password)| password);
    let values = query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .map(|(_, value)| value);
    let parts = [path].into_iter().chain(token).chain(password).chain(values);

    [url, address]
        .into_iter()
        .chain(parts.filter(|part| part.len() >= 8))
        .map(str::to_owned)
        .collect()
}

async fn post(url: &str, body: serde_json::Value) -> laravel::Result<()> {
    client::post(url)
        .json(body)
        .timeout(10.seconds())
        .ensure_successful()
        .await?;

    Ok(())
}

fn teams_card(alert: &Alert) -> serde_json::Value {
    let color = match alert.severity() {
        Severity::Outage => "attention",
        Severity::Warning => "warning",
        Severity::Info if alert.is_recovery() => "good",
        Severity::Info => "default",
    };
    let actions: Vec<serde_json::Value> = alert
        .url
        .iter()
        .map(|url| json!({ "type": "Action.OpenUrl", "title": alert.link_text(), "url": url }))
        .collect();

    json!({
        "type": "message",
        "attachments": [{
            "contentType": "application/vnd.microsoft.card.adaptive",
            "content": {
                "$schema": "http://adaptivecards.io/schemas/adaptive-card.json",
                "type": "AdaptiveCard",
                "version": "1.4",
                "body": [
                    { "type": "TextBlock", "text": alert.title, "weight": "bolder", "size": "medium", "color": color, "wrap": true },
                    { "type": "TextBlock", "text": alert.body, "wrap": true },
                ],
                "actions": actions,
            },
        }],
    })
}

// One dedup key per incident lets the recovery resolve the page the down alert opened, and reminders add to it...
fn pagerduty_event(routing_key: &str, alert: &Alert) -> serde_json::Value {
    let dedup_key = alert.thread_key();

    if alert.is_recovery() {
        return json!({ "routing_key": routing_key, "event_action": "resolve", "dedup_key": dedup_key });
    }

    let links: Vec<serde_json::Value> = alert
        .url
        .iter()
        .map(|url| json!({ "href": url, "text": alert.link_text() }))
        .collect();

    json!({
        "routing_key": routing_key,
        "event_action": "trigger",
        "dedup_key": dedup_key,
        "payload": {
            "summary": format!("{}: {}", alert.title, alert.body),
            "source": alert.monitor.as_deref().or(alert.service.as_deref()).unwrap_or("uppybase"),
            "severity": match alert.severity() {
                Severity::Outage => "critical",
                Severity::Warning => "warning",
                Severity::Info => "info",
            },
            "timestamp": alert.occurred_at,
        },
        "links": links,
    })
}

fn gotify_message(alert: &Alert) -> serde_json::Value {
    let mut message = json!({
        "title": alert.title,
        "message": alert.body,
        "priority": match alert.severity() {
            Severity::Outage => 8,
            Severity::Warning => 5,
            Severity::Info => 3,
        },
    });
    if let Some(url) = &alert.url {
        message["extras"] = json!({ "client::notification": { "click": { "url": url } } });
    }

    message
}

fn mattermost_post(alert: &Alert) -> serde_json::Value {
    let mut attachment = json!({
        "fallback": alert.title,
        "color": match alert.severity() {
            Severity::Outage => "#f87171",
            Severity::Warning => "#fbbf24",
            Severity::Info => "#34d399",
        },
        "text": mattermost_text(&alert.body),
    });
    if let Some(url) = &alert.url {
        attachment["title"] = json!(alert.link_text());
        attachment["title_link"] = json!(url);
    }

    json!({
        "text": format!("{} **{}**", alert.icon(), mattermost_text(&alert.title)),
        "attachments": [attachment],
    })
}

/// Shows text as it is. A cause can quote a page someone else controls, which must not call the whole channel
/// with `@channel` or `<!channel>`: a zero-width space after the sign that starts a mention prevents that.
fn mattermost_text(text: &str) -> String {
    let mut shown = String::with_capacity(text.len());
    for character in shortened(text, LONG_TEXT).chars() {
        if matches!(character, '\\' | '*' | '`' | '[') {
            shown.push('\\');
        }
        shown.push(character);
        if matches!(character, '@' | '<') {
            shown.push(ZERO_WIDTH_SPACE);
        }
    }

    shown
}

fn google_chat_message(alert: &Alert) -> serde_json::Value {
    // `<users/all>` calls everyone in the space, and `<url|text>` hides where a link goes...
    let shown = |text: &str| shortened(text, LONG_TEXT).replace('<', &format!("<{ZERO_WIDTH_SPACE}"));
    let link = alert.url.as_deref().map(|url| format!("\n{url}")).unwrap_or_default();

    json!({
        "text": format!("{} {}\n{}{link}", alert.icon(), shown(&alert.title), shown(&alert.body)),
        "thread": { "threadKey": alert.thread_key() },
    })
}

/// Cuts text to at most `limit` characters, the last of which then says that something is missing.
fn shortened(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_owned();
    }

    text.chars().take(limit.saturating_sub(1)).chain(['…']).collect()
}
