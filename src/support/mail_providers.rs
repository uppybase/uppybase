use laravel::config::mail::Resend;
use laravel::http::client::{self, Response};
use laravel::mail::{Address, Email, SentMessage, Transport};
use laravel::prelude::*;
use serde_json::{Map, Value, json};

use crate::models::MailgunRegion;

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
            .header("Idempotency-Key", email.id())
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
        accepted(response, "MailerSend", "message")?;

        Ok(id.map_or_else(SentMessage::default, SentMessage::new))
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

/// The provider's JSON answer, or its own explanation of why it turned the email down.
fn accepted(response: Response, provider: &'static str, message_field: &str) -> laravel::Result<Value> {
    let body = response.json::<Value>().unwrap_or_default();
    if response.successful() {
        return Ok(body);
    }

    let message = body
        .get(message_field)
        .and_then(Value::as_str)
        .map_or_else(|| response.text().into_owned(), str::to_owned);

    let status = response.status().as_u16();
    let response = client::Error::Status(Box::new(response));

    Err(laravel::Error::new(
        500,
        Rejected {
            provider,
            status,
            message,
            response,
        },
    ))
}

/// Keeps the HTTP response as its source, which is how a queued email tells a refusal from an outage worth retrying.
#[derive(Debug, thiserror::Error)]
#[error("{provider} rejected the email with HTTP {status}: {message}")]
struct Rejected {
    provider: &'static str,
    status: u16,
    message: String,
    #[source]
    response: client::Error,
}

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
struct Unsendable(String);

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
    laravel::Error::new(500, Unsendable(reason.into()))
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
