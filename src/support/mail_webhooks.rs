//! What mail providers tell afterwards about the emails they took: how they sign it and how they say it. Another
//! provider needs an entry in [`PROVIDERS`], a way to check its signature and a way to read its events.

use hmac::{Hmac, KeyInit, Mac};
use laravel::http::Request;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::Sha256;
use subtle::ConstantTimeEq;

use crate::models::{MailProvider, MailStatus};

/// The providers whose webhooks this installation understands.
pub const PROVIDERS: [MailProvider; 2] = [MailProvider::Shipmail, MailProvider::Mailersend];

/// The headers that carry a signature, which a webhook needs to keep when one server passes it to another.
pub const SIGNATURE_HEADERS: [&str; 4] = [
    "signature",
    "x-shipmail-signature",
    "x-shipmail-signature-previous",
    "x-shipmail-timestamp",
];

/// MailerSend signs its test messages with this, for everyone the same and published in its documentation.
pub const MAILERSEND_TEST_SECRET: &str = "test_Am3L1GuOIc4blLUuHqAPxxwkZaJyEk8G";
/// How far off the clock of a signature may be, so an old webhook cannot be sent again.
const TOLERANCE_SECONDS: i64 = 300;
const LONGEST_REASON: usize = 500;

/// How a webhook names the email it is about.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Named {
    /// By the reference this installation gave it.
    Ours(Uuid),
    /// By the id the provider gave it.
    Theirs(String),
}

/// What became of one email.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MailNews {
    pub provider: MailProvider,
    pub message: Named,
    pub status: MailStatus,
    pub reason: Option<String>,
    pub happened_at: Option<Timestamp>,
    /// About an email that a test key only pretended to send.
    pub is_test: bool,
}

/// The provider a webhook address belongs to.
pub fn provider(name: &str) -> Option<MailProvider> {
    PROVIDERS.into_iter().find(|provider| self::name(*provider) == name)
}

/// What a provider is called in its webhook address.
pub fn name(provider: MailProvider) -> String {
    format!("{provider:?}").to_lowercase()
}

/// Whether a webhook only tries out the address. The secret it is signed with is public, so it proves nothing and must
/// lead to nothing.
pub fn is_trial(provider: MailProvider, request: &Request, body: &[u8]) -> bool {
    provider == MailProvider::Mailersend
        && serde_json::from_slice::<Value>(body).is_ok_and(|event| event["type"] == "webhook.test")
        && signs(MAILERSEND_TEST_SECRET, &[body], request.header("signature"))
}

pub fn is_signed(provider: MailProvider, secret: &str, request: &Request, body: &[u8]) -> bool {
    // MailerSend's own test secret, saved by mistake, would let anyone write here.
    if secret.is_empty() || secret == MAILERSEND_TEST_SECRET {
        return false;
    }

    match provider {
        MailProvider::Mailersend => signs(secret, &[body], request.header("signature")),
        MailProvider::Shipmail => {
            let stamp = request.header("x-shipmail-timestamp").unwrap_or_default();
            let is_recent = stamp.parse::<i64>().is_ok_and(|moment| {
                laravel::now().timestamp().as_second().abs_diff(moment) <= TOLERANCE_SECONDS as u64
            });
            let signed = [b"v1=".as_slice(), stamp.as_bytes(), b"\n", body];

            // For a day after a new secret, the old one still signs in the second header.
            is_recent
                && ["x-shipmail-signature", "x-shipmail-signature-previous"]
                    .iter()
                    .any(|header| signs(secret, &signed, request.header(*header)))
        }
        _ => false,
    }
}

fn signs(secret: &str, parts: &[&[u8]], signature: Option<&str>) -> bool {
    let Some(given) = signature.and_then(|signature| hex::decode(signature.trim()).ok()) else {
        return false;
    };
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("HMAC takes a key of any length");
    for part in parts {
        mac.update(part);
    }

    mac.finalize().into_bytes().as_slice().ct_eq(&given).into()
}

/// Reads an event. `None` is one that says nothing about an email of ours, such as a click or a test.
pub fn read(provider: MailProvider, body: &[u8]) -> Option<MailNews> {
    let event: Value = serde_json::from_slice(body).ok()?;

    match provider {
        MailProvider::Shipmail => read_shipmail(&event),
        MailProvider::Mailersend => read_mailersend(&event),
        _ => None,
    }
}

fn read_shipmail(event: &Value) -> Option<MailNews> {
    let data = &event["data"];
    let status = match event["event_type"].as_str()? {
        "message.sent" => MailStatus::Sent,
        "message.delayed" => MailStatus::Delayed,
        "message.delivered" => MailStatus::Delivered,
        "message.bounced" => MailStatus::Bounced,
        "message.complained" => MailStatus::Complained,
        _ => return None,
    };
    let recipient = &data["recipients"][0];
    let reason = match recipient["suppressed"].as_bool() {
        Some(true) => Some("The address is on the list of addresses Shipmail no longer sends to.".to_owned()),
        _ => text(&recipient["smtp_response"]).or_else(|| text(&recipient["diagnostic_code"])),
    };

    Some(MailNews {
        provider: MailProvider::Shipmail,
        // Everything this app sends has a reference, so anything without one is another app's on the same account.
        message: Named::Ours(data["client_reference"].as_str()?.parse().ok()?),
        status,
        reason: reason.filter(|_| tells_why(status)),
        happened_at: moment(&event["created_at"]),
        is_test: event["test"] == true,
    })
}

fn read_mailersend(event: &Value) -> Option<MailNews> {
    let data = &event["data"];
    let status = match event["type"].as_str()? {
        "activity.sent" => MailStatus::Sent,
        "activity.deferred" => MailStatus::Delayed,
        "activity.delivered" => MailStatus::Delivered,
        "activity.soft_bounced" | "activity.hard_bounced" | "activity.suppressed" => MailStatus::Bounced,
        "activity.spam_complaint" => MailStatus::Complained,
        _ => return None,
    };
    let reason = text(&data["meta"]["bounce_reason"]).or_else(|| {
        (event["type"] == "activity.suppressed")
            .then(|| "The address is on the list of addresses MailerSend no longer sends to.".to_owned())
    });

    Some(MailNews {
        provider: MailProvider::Mailersend,
        message: Named::Theirs(text(&data["message_id"])?),
        status,
        reason: reason.filter(|_| tells_why(status)),
        happened_at: moment(&event["created_at"]),
        is_test: false,
    })
}

fn tells_why(status: MailStatus) -> bool {
    matches!(status, MailStatus::Delayed | MailStatus::Bounced)
}

fn text(value: &Value) -> Option<String> {
    let text: String = value
        .as_str()?
        .replace('\0', "")
        .trim()
        .chars()
        .take(LONGEST_REASON)
        .collect();

    (!text.is_empty()).then_some(text)
}

fn moment(value: &Value) -> Option<Timestamp> {
    let moment: Timestamp = value.as_str()?.parse().ok()?;

    Some(moment.min(laravel::now().timestamp()))
}
