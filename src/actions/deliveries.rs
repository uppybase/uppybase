use laravel::http::client;
use laravel::mail as mailer;
use laravel::prelude::*;
use laravel::str::Uuid;
use serde_json::json;

use crate::actions::alerts::{Alert, Severity};
use crate::actions::logs::{self, Event};
use crate::mail::{self, AlertMail};
use crate::models::{ChannelConfig, NotificationChannel};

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
    let error = error.map(|error| without_secrets(&channel.config, &error.to_string()));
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

// An HTTP error names the address it could not reach, and for most channels that address is the secret.
fn without_secrets(config: &ChannelConfig, message: &str) -> String {
    let secrets: Vec<&str> = match config {
        ChannelConfig::Email { .. } => vec![],
        ChannelConfig::Slack { webhook_url }
        | ChannelConfig::Discord { webhook_url }
        | ChannelConfig::Teams { webhook_url } => vec![webhook_url],
        ChannelConfig::Telegram { bot_token, .. } => vec![bot_token],
        ChannelConfig::Ntfy { access_token, .. } => access_token.iter().map(String::as_str).collect(),
        ChannelConfig::Pagerduty { routing_key } => vec![routing_key],
        ChannelConfig::Webhook { url } => vec![url],
    };

    secrets
        .into_iter()
        .filter(|secret| !secret.is_empty())
        .fold(message.to_string(), |message, secret| {
            message.replace(secret, "[hidden]")
        })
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
