use laravel::mail::{Address, Mailable, Message, TransportOption};
use laravel::str::Uuid;
use laravel::time::Timestamp;
use laravel::view::{data, view};
use serde::{Deserialize, Serialize};

use crate::actions::alerts::Alert;
use crate::http::middleware::host_of;
use crate::models::{MailKind, MailSettings, PageMailKind, Role, StatusPage};

/// Who an email comes from and where answers to it go.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sender {
    /// `None` sends from `MAIL_FROM_ADDRESS`.
    pub from: Option<Address>,
    pub reply_to: Option<Address>,
}

impl Sender {
    fn message(&self, kind: MailKind) -> Message {
        self.message_about(kind, None)
    }

    fn message_about(&self, kind: MailKind, reference: Option<Uuid>) -> Message {
        let mut message = Message::new().with(Purpose { kind, reference });
        if let Some(from) = &self.from {
            message = message.from(from.clone());
        }
        if let Some(reply_to) = &self.reply_to {
            message = message.reply_to(reply_to.clone());
        }

        message
    }
}

/// What an email is for. It travels beside the email to the transport, which logs it, and is never part of what is
/// sent.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Purpose {
    pub kind: MailKind,
    /// The record the email belongs to. Sending the email again keeps it, so a provider can tell a second attempt from
    /// a second email.
    pub reference: Option<Uuid>,
}

impl TransportOption for Purpose {
    const NAME: &'static str = "uppybase.purpose";
}

/// The sender an admin chose in the mail settings.
pub async fn sender() -> laravel::Result<Sender> {
    Ok(MailSettings::current()
        .await?
        .map(|settings| settings.sender())
        .unwrap_or_default())
}

/// The same sender under the name of a status page, which is what its visitors know.
pub async fn page_sender(page: &StatusPage) -> laravel::Result<Sender> {
    let sender = sender().await?;
    let from = sender.from.unwrap_or_else(|| laravel::config().mail.from.clone());

    Ok(Sender {
        // Some providers refuse a name with these in it.
        from: Some(from.with_name(page.name.replace(['<', '>'], ""))),
        reply_to: sender.reply_to,
    })
}

/// The link that lets someone who forgot their password choose a new one.
pub struct ResetPassword {
    pub sender: Sender,
    pub name: String,
    pub url: String,
}

impl Mailable for ResetPassword {
    fn build(&self) -> laravel::Result<Message> {
        let Self { name, url, .. } = self;

        Ok(self
            .sender
            .message(MailKind::PasswordReset)
            .subject("Reset your uppybase password")
            .html(view(
                "mail.reset-password",
                data! { name, url, installation => installation() },
            ))
            .text(format!(
                "Hi {name},\n\n\
                 Someone asked to reset the password of your uppybase account. Choose a new one here:\n\
                 {url}\n\n\
                 The link works once and expires in 60 minutes. If you didn't ask for this, ignore this email \
                 and your password stays the same.",
            )))
    }
}

/// An offer to join, with the link that creates the account.
pub struct TeamInvitation {
    pub sender: Sender,
    pub inviter: String,
    pub role: Role,
    pub url: String,
}

impl Mailable for TeamInvitation {
    fn build(&self) -> laravel::Result<Message> {
        let Self { inviter, url, .. } = self;
        let role = match self.role {
            Role::Admin => "an admin",
            Role::Viewer => "a viewer",
        };

        Ok(self
            .sender
            .message(MailKind::Invitation)
            .subject("You're invited to uppybase")
            .html(view(
                "mail.team-invitation",
                data! { inviter, role, url, installation => installation() },
            ))
            .text(format!(
                "{inviter} invited you to join uppybase as {role}.\n\n\
                 Create your account here:\n\
                 {url}\n\n\
                 The link works once and expires in 7 days. If you weren't expecting this, ignore this email.",
            )))
    }
}

/// What an email notification channel receives: a monitor going down or recovering, or a test.
pub struct AlertMail {
    pub sender: Sender,
    pub alert: Alert,
    /// The record of the alert, which all attempts share. A test has none.
    pub delivery_id: Option<Uuid>,
}

impl Mailable for AlertMail {
    fn build(&self) -> laravel::Result<Message> {
        let alert = &self.alert;
        let time = alert.occurred_at.strftime("%-d %b %Y, %H:%M UTC").to_string();
        let (tone, label) = match alert.event.as_str() {
            "service.down" => ("down", "Down"),
            "service.still_down" => ("down", "Still down"),
            "service.up" => ("up", "Recovered"),
            _ => ("warning", "Warning"),
        };

        Ok(self
            .sender
            .message_about(MailKind::Alert, self.delivery_id)
            .subject(&alert.title)
            .html(view(
                "mail.alert",
                data! { alert, time, tone, label, installation => installation() },
            ))
            .text(alert.text()))
    }
}

/// Proves to an admin that the mail settings deliver.
pub struct TestMail {
    pub sender: Sender,
}

impl Mailable for TestMail {
    fn build(&self) -> laravel::Result<Message> {
        Ok(self
            .sender
            .message(MailKind::Test)
            .subject("Test email from uppybase")
            .text(format!(
                "If you can read this, uppybase at {} can send email.",
                installation()
            )))
    }
}

/// Tells the admins a backup did not make it, since nobody watches the backups page every day.
pub struct BackupFailed {
    pub sender: Sender,
    /// Each destination that has no backup, with what went wrong there.
    pub failures: Vec<(String, String)>,
}

impl Mailable for BackupFailed {
    fn build(&self) -> laravel::Result<Message> {
        let failures = self
            .failures
            .iter()
            .map(|(destination, error)| format!("- {destination}: {error}"))
            .collect::<Vec<_>>()
            .join("\n");

        Ok(self
            .sender
            .message(MailKind::AdminNotice)
            .subject(format!("A backup of uppybase at {} failed", installation()))
            .text(format!(
                "A database backup did not complete:\n\n\
                 {failures}\n\n\
                 Until one succeeds, the newest backup you can restore is the last one that completed. \
                 See the list and try again here:\n\
                 {}/settings/backups",
                laravel::config().app.url.trim_end_matches('/'),
            )))
    }
}

/// Warns the people who rely on an API key that it stops working soon, while there is still time to rotate it.
pub struct ApiKeyExpiring {
    pub sender: Sender,
    pub name: String,
    pub is_team: bool,
    pub expires_at: Timestamp,
}

impl Mailable for ApiKeyExpiring {
    fn build(&self) -> laravel::Result<Message> {
        let kind = if self.is_team {
            "team API key"
        } else {
            "personal API key"
        };
        let date = self.expires_at.strftime("%-d %b %Y, %H:%M UTC").to_string();

        Ok(self
            .sender
            .message(MailKind::AdminNotice)
            .subject(format!("The {kind} {} expires soon", self.name))
            .text(format!(
                "The {kind} \"{}\" on uppybase at {} expires on {date}. \
                 Anything still using it gets 401 from then on.\n\n\
                 Rotate it to get a new token that keeps the key's name and access, \
                 then replace the old token wherever it is used:\n\
                 {}/settings/api-keys",
                self.name,
                installation(),
                laravel::config().app.url.trim_end_matches('/'),
            )))
    }
}

/// Tells the admins that a monitor went down and no automation told anyone, so the silence is not mistaken for calm.
pub struct AlertingFailed {
    pub sender: Sender,
    pub monitor: String,
    /// Why nobody was alerted, as a sentence.
    pub reason: String,
}

impl Mailable for AlertingFailed {
    fn build(&self) -> laravel::Result<Message> {
        Ok(self
            .sender
            .message(MailKind::AdminNotice)
            .subject(format!("Nobody was alerted that {} is down", self.monitor))
            .text(format!(
                "{} went down on uppybase at {}, and no alert was sent: {}\n\n\
                 Check which automations cover this monitor here:\n\
                 {}/automations",
                self.monitor,
                installation(),
                self.reason,
                laravel::config().app.url.trim_end_matches('/'),
            )))
    }
}

/// Tells the admins the installation reached its alert limit, so they know alerts are missing and why.
pub struct AlertsPaused {
    pub sender: Sender,
    /// The alerts per hour the installation allows.
    pub limit: i32,
}

impl Mailable for AlertsPaused {
    fn build(&self) -> laravel::Result<Message> {
        Ok(self
            .sender
            .message(MailKind::AdminNotice)
            .subject(format!("Alerts are paused on uppybase at {}", installation()))
            .text(format!(
                "uppybase at {} has sent {} alerts within an hour, which is the most it is set to send. \
                 Further alerts are held back until fewer than that were sent in the past hour; \
                 each channel then gets one message saying how many it missed and about which monitors.\n\n\
                 Monitors are still being checked, and their state is up to date in the app.\n\n\
                 If this many alerts are expected, raise the limit or turn it off here:\n\
                 {}/alerting/limits",
                installation(),
                self.limit,
                laravel::config().app.url.trim_end_matches('/'),
            )))
    }
}

/// Tells the admins a channel gave up on an alert after every attempt, and where the alert went instead.
pub struct ChannelFailed {
    pub sender: Sender,
    pub channel: String,
    pub error: String,
    pub fallback: Fallback,
}

/// What became of an alert its channel could not deliver.
#[derive(Clone, Debug, PartialEq)]
pub enum Fallback {
    /// Passed to the channel's backup, by name.
    SentTo(String),
    /// The backup's limits held it back; it is counted in the backup's next summary.
    HeldAt(String),
    /// The channel has no backup that is turned on.
    Missing,
    /// The alert was itself a backup's, which is not passed on again.
    AlreadyBackup,
}

impl Mailable for ChannelFailed {
    fn build(&self) -> laravel::Result<Message> {
        let outcome = match &self.fallback {
            Fallback::SentTo(backup) => format!("The alert went to {backup} instead."),
            Fallback::HeldAt(backup) => {
                format!("The alert went to {backup} instead, whose limit held it back for its next summary.")
            }
            Fallback::Missing => "The alert went nowhere else: there is no backup channel.".to_owned(),
            Fallback::AlreadyBackup => {
                "The alert was already a backup for another channel, so it went nowhere else.".to_owned()
            }
        };

        Ok(self
            .sender
            .message(MailKind::AdminNotice)
            .subject(format!("{} could not deliver an alert", self.channel))
            .text(format!(
                "The channel {} on uppybase at {} could not deliver an alert after every attempt: {}\n\n\
                 {}\n\n\
                 This is the only email about this channel for the next hour. Check its settings, \
                 or choose a backup channel, here:\n\
                 {}/notifications",
                self.channel,
                installation(),
                self.error,
                outcome,
                laravel::config().app.url.trim_end_matches('/'),
            )))
    }
}

/// Asks a visitor of a status page whether they want its news. Nothing in it says who runs the page beyond what the
/// page itself shows.
pub struct ConfirmSubscription {
    pub sender: Sender,
    /// Shared by all attempts.
    pub reference: Uuid,
    pub page: String,
    pub page_url: String,
    /// Where they confirm. It only shows a button, as mail scanners open links too.
    pub url: String,
}

impl Mailable for ConfirmSubscription {
    fn build(&self) -> laravel::Result<Message> {
        let Self {
            page, page_url, url, ..
        } = self;

        Ok(self
            .sender
            .message_about(MailKind::SubscriptionConfirmation, Some(self.reference))
            .subject(one_line(&format!("Confirm your subscription to {page}")))
            .html(view("mail.confirm-subscription", data! { page, page_url, url }))
            .text(format!(
                "Someone asked to get the news of {page} at this address. If that was you, confirm it here:\n\
                 {url}\n\n\
                 If it wasn't you, ignore this email. Without a confirmation the address is forgotten within two days.",
            )))
    }
}

/// What a subscriber of a status page gets when there is news. It says only what the page shows.
pub struct PageNews {
    pub sender: Sender,
    pub delivery_id: Uuid,
    pub kind: PageMailKind,
    pub page: String,
    pub page_url: String,
    pub subject: String,
    pub body: Option<String>,
    /// Takes a POST from mail programs that offer to unsubscribe, and shows a button to people who open it.
    pub unsubscribe_url: String,
}

impl Mailable for PageNews {
    fn build(&self) -> laravel::Result<Message> {
        let Self {
            page,
            page_url,
            subject,
            body,
            unsubscribe_url,
            ..
        } = self;
        let (tone, label) = match self.kind {
            PageMailKind::Announcement => ("test", "Announcement"),
            PageMailKind::Update => ("test", "Update"),
            PageMailKind::Outage => ("down", "Down"),
            PageMailKind::Recovery => ("up", "Recovered"),
        };
        let text = body.as_deref().map_or_else(String::new, |body| format!("{body}\n\n"));

        Ok(self
            .sender
            .message_about(MailKind::PageNews, Some(self.delivery_id))
            .subject(one_line(subject))
            .header("List-Unsubscribe", format!("<{unsubscribe_url}>"))
            .header("List-Unsubscribe-Post", "List-Unsubscribe=One-Click")
            .html(view(
                "mail.page-news",
                data! { page, page_url, subject, body, unsubscribe_url, tone, label },
            ))
            .text(format!(
                "{subject}\n\n{text}See {page}: {page_url}\n\n\
                 You're getting this because you subscribed to this page. Unsubscribe: {unsubscribe_url}",
            )))
    }
}

/// People put anything in a name, but a subject is one line.
fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The host of this installation's APP_URL, so recipients can tell which uppybase sent the email.
fn installation() -> String {
    host_of(&laravel::config().app.url)
}
