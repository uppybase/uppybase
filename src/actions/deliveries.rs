use laravel::http::client;
use laravel::mail as mailer;
use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::str::{Uuid, uuid7};
use serde_json::json;

use crate::actions::alerts::{Alert, Severity};
use crate::actions::logs::{self, Event};
use crate::automations::limits::Limits;
use crate::automations::notices;
use crate::jobs::SendAlert;
use crate::mail::{self, AlertMail, Fallback};
use crate::models::{AlertDelivery, ChannelConfig, DeliveryKind, DeliveryStatus, NotificationChannel};

const ZERO_WIDTH_SPACE: char = '\u{200B}';

/// More than any alert should say, and well within what chat services take in one message.
const LONG_TEXT: usize = 3_000;

/// Sends an alert to a channel. Every attempt at one delivery passes the same `delivery_id`; a test has none.
pub async fn deliver(channel: &NotificationChannel, alert: &Alert, delivery_id: Option<Uuid>) -> laravel::Result<()> {
    match &*channel.config {
        ChannelConfig::Email { to } => {
            mailer::to(to)
                .send(AlertMail {
                    sender: mail::sender().await?,
                    alert: alert.clone(),
                    delivery_id,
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
        ChannelConfig::Pushover {
            access_token,
            user_key,
            device,
            emergency,
        } => {
            let mut message = pushover_message(alert, *emergency);
            message["token"] = json!(access_token);
            message["user"] = json!(user_key);
            if let Some(device) = device {
                message["device"] = json!(device);
            }

            post("https://api.pushover.net/1/messages.json", message).await?;
        }
        ChannelConfig::Matrix {
            homeserver,
            room_id,
            access_token,
        } => {
            // The server drops a transaction it has seen before, so an attempt that did arrive is not shown twice...
            let transaction = delivery_id.unwrap_or_else(uuid7);

            client::put("{+homeserver}/_matrix/client/v3/rooms/{room}/send/m.room.message/{transaction}")
                .url_parameters([
                    ("homeserver", homeserver.trim_end_matches('/')),
                    ("room", room_id),
                    ("transaction", &transaction.to_string()),
                ])
                .token(access_token)
                .json(matrix_message(alert))
                .timeout(10.seconds())
                .ensure_successful()
                .await?;
        }
        ChannelConfig::Apprise {
            url,
            config_key,
            tags,
            username,
            password,
        } => {
            let request = client::post(format!("{}/notify/{config_key}", url.trim_end_matches('/')))
                .redact_url()
                .accept_json()
                .json(apprise_message(alert, tags.as_deref()));
            let request = match password {
                Some(password) => request.basic_auth(username.as_deref().unwrap_or_default(), password),
                None => request,
            };

            // It answers once every service behind the key was tried, so it gets longer than a single service...
            let response = request.timeout(20.seconds()).ensure_successful().await?;

            // Older servers answer like this, and send nothing, when they do not know the key.
            if response.status() == StatusCode::NO_CONTENT {
                return Err(laravel::Error::msg(
                    "Apprise has nothing saved under this configuration key.",
                ));
            }
        }
    }

    Ok(())
}

/// Records that a channel could not deliver an alert, passes it on to the channel's backup, and tells the admins.
pub async fn give_up(
    channel: &NotificationChannel,
    alert: &Alert,
    delivery_id: Option<Uuid>,
    error: &laravel::Error,
) -> laravel::Result<()> {
    finish(channel, alert, delivery_id, Some(error)).await?;
    let fallback = fall_back(channel, alert, delivery_id).await?;

    if let Fallback::SentTo(backup) | Fallback::HeldAt(backup) = &fallback {
        logs::record(Event::AlertPassedToBackup)
            .by_system()
            .on(channel)
            .with("alert", &alert.event)
            .with("monitor", alert.monitor.as_ref().or(alert.service.as_ref()))
            .with("backup", backup)
            .await?;
    }

    notices::channel_failed(channel, &error.to_string(), fallback).await;

    Ok(())
}

/// What became of an alert at the channel's backup, when it went there.
pub async fn backup_of(delivery_id: Uuid) -> laravel::Result<Option<AlertDelivery>> {
    AlertDelivery::query()
        .filter(AlertDelivery::backup_for_id.eq(delivery_id))
        .first()
        .await
}

/// Sends the alert to the channel's backup as a delivery of its own, under the same limits as
/// any other alert. An alert that was already a backup's goes no further, so a chain of
/// backups never passes one alert along it.
async fn fall_back(
    channel: &NotificationChannel,
    alert: &Alert,
    delivery_id: Option<Uuid>,
) -> laravel::Result<Fallback> {
    let failed = match delivery_id {
        Some(id) => AlertDelivery::find(id).await?,
        None => None,
    };
    let Some(failed) = failed else {
        return Ok(Fallback::Missing);
    };

    if failed.backup_for_id.is_some() {
        return Ok(Fallback::AlreadyBackup);
    }

    if let Some(told) = backup_of(failed.id).await? {
        return Ok(Fallback::SentTo(told.channel_name));
    }

    let backup = match channel.backup_channel_id {
        Some(id) => NotificationChannel::find(id).await?,
        None => None,
    };
    let Some(backup) = backup.filter(|backup| backup.enabled) else {
        return Ok(Fallback::Missing);
    };

    // No limit holds a summary back, wherever it ends up...
    let mut limits = Limits::outside_a_run().await?;
    let reason = match failed.kind {
        DeliveryKind::Summary => None,
        _ => limits.check(&backup).await?,
    };

    let delivery = create!(AlertDelivery {
        team_id: failed.team_id,
        flow_run_id: failed.flow_run_id,
        node_id: failed.node_id.clone(),
        notification_channel_id: Some(backup.id),
        channel_name: backup.name.clone(),
        channel_kind: backup.kind,
        incident_id: failed.incident_id,
        event: failed.event.clone(),
        kind: failed.kind,
        status: if reason.is_some() {
            DeliveryStatus::Held
        } else {
            DeliveryStatus::Queued
        },
        held_by: reason,
        backup_for_id: Some(failed.id),
        created_at: laravel::now(),
    })
    .await?;

    if reason.is_some() {
        limits.held(&delivery, &backup).await?;

        return Ok(Fallback::HeldAt(backup.name));
    }

    SendAlert {
        channel_id: backup.id,
        alert: alert.clone(),
        delivery_id: Some(delivery.id),
    }
    .dispatch()
    .await?;

    Ok(Fallback::SentTo(backup.name))
}

/// Logs how an alert ended, and keeps that on its record.
pub async fn finish(
    channel: &NotificationChannel,
    alert: &Alert,
    delivery_id: Option<Uuid>,
    error: Option<&laravel::Error>,
) -> laravel::Result<()> {
    let error = record(channel, alert, error).await?;
    let status = match error {
        Some(_) => DeliveryStatus::Failed,
        None => DeliveryStatus::Sent,
    };

    mark(delivery_id, status, error).await
}

pub async fn mark(delivery_id: Option<Uuid>, status: DeliveryStatus, error: Option<String>) -> laravel::Result<()> {
    let Some(id) = delivery_id else {
        return Ok(());
    };

    update!(AlertDelivery::query().filter(AlertDelivery::id.eq(id)) {
        status,
        error,
    })
    .await?;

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
        ChannelConfig::Gotify { access_token, .. } | ChannelConfig::Matrix { access_token, .. } => {
            vec![access_token.clone()]
        }
        ChannelConfig::Pushover {
            access_token, user_key, ..
        } => vec![access_token.clone(), user_key.clone()],
        ChannelConfig::Apprise {
            config_key, password, ..
        } => [config_key].into_iter().chain(password).cloned().collect(),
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

fn pushover_message(alert: &Alert, emergency: bool) -> serde_json::Value {
    let is_outage = alert.severity() == Severity::Outage;
    let mut message = json!({
        "title": shortened(&alert.title, 250),
        "message": shortened(&alert.body, 1_024),
        "timestamp": alert.occurred_at.as_second(),
        "priority": i32::from(is_outage),
    });
    if let Some(url) = &alert.url {
        message["url"] = json!(url);
        message["url_title"] = json!(alert.link_text());
    }
    // Sounds again every minute, for an hour or until someone confirms it...
    if is_outage && emergency {
        message["priority"] = json!(2);
        message["retry"] = json!(60);
        message["expire"] = json!(3_600);
    }

    message
}

fn matrix_message(alert: &Alert) -> serde_json::Value {
    let title = shortened(&alert.title, LONG_TEXT);
    let body = shortened(&alert.body, LONG_TEXT);
    let icon = alert.icon();
    let mut text = format!("{icon} {title}\n{body}");
    // A cause can quote the HTML of a page someone else controls...
    let mut html = format!("{icon} <strong>{}</strong><br>{}", escaped(&title), escaped(&body));
    if let Some(url) = &alert.url {
        text += &format!("\n{url}");
        html += &format!("<br><a href=\"{}\">{}</a>", escaped(url), alert.link_text());
    }

    json!({
        "msgtype": "m.text",
        "body": text,
        "format": "org.matrix.custom.html",
        "formatted_body": html,
        // Without it, older servers look for `@room` in the text and call everyone in the room.
        "m.mentions": {},
    })
}

fn apprise_message(alert: &Alert, tags: Option<&str>) -> serde_json::Value {
    let link = alert.url.as_deref().map(|url| format!("\n{url}")).unwrap_or_default();
    let mut message = json!({
        "title": alert.title,
        "body": format!("{}{link}", alert.body),
        "type": match alert.severity() {
            Severity::Outage => "failure",
            Severity::Warning => "warning",
            Severity::Info if alert.is_recovery() => "success",
            Severity::Info => "info",
        },
        "format": "text",
    });
    if let Some(tags) = tags {
        message["tag"] = json!(tags);
    }

    message
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Cuts text to at most `limit` characters, the last of which then says that something is missing.
fn shortened(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_owned();
    }

    text.chars().take(limit.saturating_sub(1)).chain(['…']).collect()
}
