use laravel::config::mail::Resend;
use laravel::http::client::{self, Response};
use laravel::mail::{Address, Email, SentMessage, Transport};
use laravel::prelude::*;
use serde_json::{Map, Value, json};

use crate::mail::Purpose;
use crate::models::MailgunRegion;
use crate::support::mail_verdict::{Refused, Verdict, wait_seconds};

/// Sends email with Resend's `POST /emails`, as the framework's own `resend` mailer does.
pub struct ResendTransport {
    settings: Resend,
}

impl ResendTransport {
    pub fn new(settings: Resend) -> Self {
        Self { settings }
    }
}

impl Transport for ResendTransport {
    async fn send(&self, email: &Email) -> laravel::Result<SentMessage> {
        if self.settings.key.is_empty() {
            return Err(unsendable("the Resend mailer has no API key"));
        }
        without_attachments(email, "Resend")?;

        let mut body = json!({
            "from": email.from().to_string(),
            "to": formatted(email.to()),
            "subject": email.subject(),
        });
        let fields = object(&mut body);
        for (field, addresses) in [("cc", email.cc()), ("bcc", email.bcc()), ("reply_to", email.reply_to())] {
            if !addresses.is_empty() {
                fields.insert(field.into(), formatted(addresses).into());
            }
        }
        insert_bodies(fields, email, "html", "text");
        if !email.headers().is_empty() {
            let headers: Map<String, Value> = email
                .headers()
                .iter()
                .map(|(name, value)| (name.clone(), value.clone().into()))
                .collect();
            fields.insert("headers".into(), headers.into());
        }

        let response = client::post(format!("{}/emails", self.settings.endpoint.trim_end_matches('/')))
            .token(&self.settings.key)
            .header("Idempotency-Key", reference(email)?)
            .json(body)
            .timeout(self.settings.timeout)
            .await?;

        accepted(response, "Resend", "message").map(|body| sent(&body, "id"))
    }
}

/// Sends email with Postmark's `POST /email`.
pub struct PostmarkTransport {
    pub token: String,
}

impl Transport for PostmarkTransport {
    async fn send(&self, email: &Email) -> laravel::Result<SentMessage> {
        without_attachments(email, "Postmark")?;

        let mut body = json!({
            "From": email.from().to_string(),
            "To": formatted(email.to()).join(","),
            "Subject": email.subject(),
        });
        let fields = object(&mut body);
        for (field, addresses) in [("Cc", email.cc()), ("Bcc", email.bcc()), ("ReplyTo", email.reply_to())] {
            if !addresses.is_empty() {
                fields.insert(field.into(), formatted(addresses).join(",").into());
            }
        }
        insert_bodies(fields, email, "HtmlBody", "TextBody");
        if !email.headers().is_empty() {
            let headers: Vec<Value> = email
                .headers()
                .iter()
                .map(|(name, value)| json!({ "Name": name, "Value": value }))
                .collect();
            fields.insert("Headers".into(), headers.into());
        }

        let response = client::post("https://api.postmarkapp.com/email")
            .header("X-Postmark-Server-Token", &self.token)
            .header("Accept", "application/json")
            .json(body)
            .timeout(10.seconds())
            .await?;

        accepted(response, "Postmark", "Message").map(|body| sent(&body, "MessageID"))
    }
}

/// Sends email with MailerSend's `POST /v1/email`.
pub struct MailerSendTransport {
    pub key: String,
}

impl Transport for MailerSendTransport {
    async fn send(&self, email: &Email) -> laravel::Result<SentMessage> {
        without_attachments(email, "MailerSend")?;

        let mut body = json!({
            "from": named(email.from()),
            "to": email.to().iter().map(named).collect::<Vec<_>>(),
            "subject": email.subject(),
        });
        let fields = object(&mut body);
        for (field, addresses) in [("cc", email.cc()), ("bcc", email.bcc())] {
            if !addresses.is_empty() {
                fields.insert(field.into(), addresses.iter().map(named).collect());
            }
        }
        if let Some(reply_to) = email.reply_to().first() {
            fields.insert("reply_to".into(), named(reply_to));
        }
        insert_bodies(fields, email, "html", "text");
        if !email.headers().is_empty() {
            let headers: Vec<Value> = email
                .headers()
                .iter()
                .map(|(name, value)| json!({ "name": name, "value": value }))
                .collect();
            fields.insert("headers".into(), headers.into());
        }

        let mut response = self.post(&body).await?;
        // Only the larger plans take headers. The email matters more than they do, so it goes without.
        if response.status().as_u16() == 422 && object(&mut body).remove("headers").is_some() {
            response = self.post(&body).await?;
        }

        // MailerSend answers 202 with an empty body and names the message in a header...
        let id = response.header("x-message-id").map(str::to_owned);
        let is_paused = response.header("x-send-paused") == Some("true");
        accepted(response, "MailerSend", "message")?;

        // ...unless every recipient is on its suppression list, which it accepts just the same.
        let Some(id) = id else {
            return Err(Refused {
                verdict: Verdict::Suppressed,
                message: "MailerSend sends nothing to this address: it is on the suppression list.".into(),
                response: None,
            }
            .into());
        };
        if is_paused {
            tracing::warn!("MailerSend took an email but has paused sending for this account");
        }

        Ok(SentMessage::new(id))
    }
}

impl MailerSendTransport {
    async fn post(&self, body: &Value) -> laravel::Result<Response> {
        Ok(client::post("https://api.mailersend.com/v1/email")
            .token(&self.key)
            .json(body)
            .timeout(10.seconds())
            .await?)
    }
}

/// Sends email with Mailgun's `POST /v3/{domain}/messages`.
pub struct MailgunTransport {
    pub key: String,
    pub domain: String,
    pub region: MailgunRegion,
}

impl Transport for MailgunTransport {
    async fn send(&self, email: &Email) -> laravel::Result<SentMessage> {
        without_attachments(email, "Mailgun")?;

        let host = match self.region {
            MailgunRegion::Us => "api.mailgun.net",
            MailgunRegion::Eu => "api.eu.mailgun.net",
        };

        let mut form = vec![
            ("from".to_owned(), email.from().to_string()),
            ("to".to_owned(), formatted(email.to()).join(",")),
            ("subject".to_owned(), email.subject().to_owned()),
        ];
        for (field, addresses) in [
            ("cc", email.cc()),
            ("bcc", email.bcc()),
            ("h:Reply-To", email.reply_to()),
        ] {
            if !addresses.is_empty() {
                form.push((field.to_owned(), formatted(addresses).join(",")));
            }
        }
        for (field, body) in [("html", email.html()), ("text", email.text())] {
            if let Some(body) = body {
                form.push((field.to_owned(), body.to_owned()));
            }
        }
        for (name, value) in email.headers() {
            form.push((format!("h:{name}"), value.clone()));
        }

        let response = client::post(format!("https://{host}/v3/{}/messages", self.domain))
            .basic_auth("api", &self.key)
            .form(form)
            .timeout(10.seconds())
            .await?;

        accepted(response, "Mailgun", "message").map(|body| sent(&body, "id"))
    }
}

/// Sends email with Shipmail's `POST /messages`.
pub struct ShipmailTransport {
    pub key: String,
}

impl Transport for ShipmailTransport {
    async fn send(&self, email: &Email) -> laravel::Result<SentMessage> {
        without_attachments(email, "Shipmail")?;
        if !email.cc().is_empty() || !email.bcc().is_empty() {
            return Err(unsendable("the Shipmail mailer sends to one kind of recipient; use To"));
        }

        // Shipmail adds the name it has for this sender, and refuses any other.
        let mut body = json!({
            "from": email.from().email(),
            "to": email.to().iter().map(addressed).collect::<Vec<_>>(),
            "subject": email.subject(),
            "client_reference": reference(email)?,
        });
        let fields = object(&mut body);
        if let Some(reply_to) = email.reply_to().first() {
            fields.insert("reply_to".into(), addressed(reply_to));
        }
        insert_bodies(fields, email, "html", "text");
        let headers: Vec<Value> = email
            .headers()
            .iter()
            .filter(|(name, _)| is_taken_by_shipmail(name))
            .map(|(name, value)| json!({ "name": name, "value": value }))
            .collect();
        if !headers.is_empty() {
            fields.insert("headers".into(), headers.into());
        }

        let response = client::post("https://shipmail.to/api/v1/messages")
            .token(&self.key)
            .header("Accept", "application/json")
            .json(body)
            .timeout(10.seconds())
            .await?;
        if !response.successful() {
            return Err(refused_by_shipmail(response).into());
        }

        let body = response.json::<Value>().unwrap_or_default();
        let refused = |verdict, message: &str| -> laravel::Error {
            Refused {
                verdict,
                message: message.into(),
                response: None,
            }
            .into()
        };

        // Kept as a draft for a person to review: nothing was sent.
        if body["object"] == "held_message" {
            return Err(refused(
                Verdict::Final,
                "Shipmail held the email for review and sent nothing.",
            ));
        }

        // The answer to a reference it has seen before is the email of that time, however it ended.
        match body["status"].as_str() {
            Some("suppressed") => Err(refused(
                Verdict::Suppressed,
                "Shipmail sends nothing to this address: it is on the suppression list.",
            )),
            Some("failed" | "cancelled") => Err(refused(Verdict::Final, "Shipmail could not send the email.")),
            _ => Ok(sent(&body, "id")),
        }
    }
}

fn refused_by_shipmail(response: Response) -> Refused {
    let body = response.json::<Value>().unwrap_or_default();
    let error = &body["error"];
    let is_suppressed = error["code"] == "recipient_suppressed"
        || error["details"]
            .as_array()
            .is_some_and(|details| details.iter().any(|detail| detail["code"] == "recipient_suppressed"));
    let wait_seconds = error["retry_after"].as_i64().or_else(|| wait_seconds(&response));

    let status = response.status().as_u16();
    let verdict = match status {
        _ if is_suppressed => Verdict::Suppressed,
        _ if error["type"] == "reconciliation_required" => Verdict::Unknown,
        // Without a time to wait this is a conflict that stays, not a request still being handled.
        409 if wait_seconds.is_none() => Verdict::Final,
        _ => match Verdict::of_response(&response) {
            Verdict::Temporary { .. } => Verdict::Temporary { wait_seconds },
            verdict => verdict,
        },
    };
    let message = error["message"]
        .as_str()
        .map_or_else(|| response.text().into_owned(), str::to_owned);

    rejected("Shipmail", verdict, &message, response)
}

fn is_taken_by_shipmail(header: &str) -> bool {
    let header = header.to_ascii_lowercase();

    matches!(header.as_str(), "list-unsubscribe" | "list-unsubscribe-post") || header.starts_with("x-")
}

/// The provider's JSON answer, or its own explanation of why it turned the email down.
fn accepted(response: Response, provider: &str, message_field: &str) -> laravel::Result<Value> {
    let body = response.json::<Value>().unwrap_or_default();
    if response.successful() {
        return Ok(body);
    }

    let message = body
        .get(message_field)
        .and_then(Value::as_str)
        .map_or_else(|| response.text().into_owned(), str::to_owned);

    Err(rejected(provider, Verdict::of_response(&response), &message, response).into())
}

fn rejected(provider: &str, verdict: Verdict, message: &str, response: Response) -> Refused {
    let status = response.status().as_u16();

    Refused {
        verdict,
        message: format!("{provider} rejected the email with HTTP {status}: {message}"),
        response: Some(client::Error::Status(Box::new(response))),
    }
}

/// What tells a provider that a second attempt is the same email.
fn reference(email: &Email) -> laravel::Result<String> {
    let purpose = email.option::<Purpose>()?;

    Ok(purpose
        .and_then(|purpose| purpose.reference)
        .map_or_else(|| email.id().to_owned(), |reference| reference.to_string()))
}

fn sent(body: &Value, id_field: &str) -> SentMessage {
    body.get(id_field)
        .and_then(Value::as_str)
        .map_or_else(SentMessage::default, SentMessage::new)
}

// None of uppybase's emails carries a file, so these transports leave attachments out rather than half-support them...
fn without_attachments(email: &Email, provider: &str) -> laravel::Result<()> {
    if email.attachments().is_empty() {
        return Ok(());
    }

    Err(unsendable(format!(
        "the {provider} mailer can't send attachments; use SMTP for this email"
    )))
}

fn unsendable(reason: impl Into<String>) -> laravel::Error {
    Refused {
        verdict: Verdict::Final,
        message: reason.into(),
        response: None,
    }
    .into()
}

fn insert_bodies(fields: &mut Map<String, Value>, email: &Email, html_field: &str, text_field: &str) {
    if let Some(html) = email.html() {
        fields.insert(html_field.into(), html.into());
    }
    if let Some(text) = email.text() {
        fields.insert(text_field.into(), text.into());
    }
}

fn object(body: &mut Value) -> &mut Map<String, Value> {
    body.as_object_mut().expect("the payload is a JSON object")
}

fn formatted(addresses: &[Address]) -> Vec<String> {
    addresses.iter().map(ToString::to_string).collect()
}

fn named(address: &Address) -> Value {
    match address.name() {
        Some(name) => json!({ "email": address.email(), "name": name }),
        None => json!({ "email": address.email() }),
    }
}

fn addressed(address: &Address) -> Value {
    match address.name() {
        Some(name) => json!({ "address": address.email(), "name": name }),
        None => json!({ "address": address.email() }),
    }
}
