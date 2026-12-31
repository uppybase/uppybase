use std::future::{Future, IntoFuture};
use std::net::IpAddr;
use std::pin::Pin;

use laravel::context;
use laravel::model::create;
use laravel::str::Uuid;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::models::{
    ActorKind, Announcement, ApiKey, Flow, Invitation, LogCategory, LogEntry, LogLevel, MaintenanceWindow, Monitor,
    MonitorEnvironment, MonitorGroup, NotificationChannel, Service, SharedAnnouncement, StatusPage, Tag, User,
};

const ACTOR: &str = "log_actor";
/// Details are for a line or two of explanation; anything bigger is a bug in the caller, not something to store.
const CONTEXT_LIMIT: usize = 4_096;
/// Enough for an error message; a response body pasted into one is not worth keeping whole.
const TEXT_LIMIT: usize = 1_000;

/// Starts an entry for the log. Say what it is about with `on`, add details with `with`, then await it:
///
/// ```ignore
/// logs::record(Event::MonitorPaused).on(&monitor).await?;
/// ```
///
/// Who did it comes from the request, so handlers and actions need not pass it along. Things the app
/// does of its own accord say so with `by_system`.
pub fn record(event: Event) -> Entry {
    Entry {
        event,
        actor: None,
        subject: None,
        context: Map::new(),
    }
}

macro_rules! events {
    ($($variant:ident => $key:literal, $category:ident, $level:ident;)+) => {
        /// Everything the log can hold. A new feature adds its events here, records them where they
        /// happen, and gives each a sentence under `logs.events` in the locale file.
        ///
        /// Keys are stored with every entry, so one is never renamed or reused.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Event {
            $($variant,)+
        }

        impl Event {
            pub const ALL: &[Event] = &[$(Event::$variant,)+];

            pub fn key(self) -> &'static str {
                match self {
                    $(Event::$variant => $key,)+
                }
            }

            pub fn category(self) -> LogCategory {
                match self {
                    $(Event::$variant => LogCategory::$category,)+
                }
            }

            pub fn level(self) -> LogLevel {
                match self {
                    $(Event::$variant => LogLevel::$level,)+
                }
            }
        }
    };
}

events! {
    MonitorDown => "monitor.down", Check, Error;
    MonitorRecovered => "monitor.recovered", Check, Info;
    CertificateExpiring => "certificate.expiring", Check, Warning;
    CertificateRenewed => "certificate.renewed", Check, Info;

    AlertSent => "alert.sent", Alert, Info;
    AlertFailed => "alert.failed", Alert, Error;
    AlertPassedToBackup => "alert.passed_to_backup", Alert, Warning;
    AlertWithheld => "alert.withheld", Alert, Warning;
    NobodyAlerted => "alert.nobody_alerted", Alert, Error;
    SubscriberMailSent => "status_page.subscribers_mailed", Alert, Info;
    AlertLimitReached => "alerting.limit_reached", Alert, Warning;
    AutomationRunFailed => "automation.run_failed", Alert, Error;

    MonitorCreated => "monitor.created", Change, Info;
    MonitorUpdated => "monitor.updated", Change, Info;
    MonitorDeleted => "monitor.deleted", Change, Warning;
    MonitorPaused => "monitor.paused", Change, Info;
    MonitorResumed => "monitor.resumed", Change, Info;
    MonitorChecked => "monitor.checked", Change, Info;
    MonitorsDeleted => "monitors.deleted", Change, Warning;
    MonitorsDeleteFailed => "monitors.delete_failed", System, Error;
    MonitorsPaused => "monitors.paused", Change, Info;
    MonitorsResumed => "monitors.resumed", Change, Info;
    MonitorsGrouped => "monitors.grouped", Change, Info;
    MonitorsTagged => "monitors.tagged", Change, Info;
    MonitorsUntagged => "monitors.untagged", Change, Info;
    MonitorsIntervalChanged => "monitors.interval_changed", Change, Info;
    MonitorsEnvironmentChanged => "monitors.environment_changed", Change, Info;
    MonitorsChannelsChanged => "monitors.channels_changed", Change, Info;
    MonitorsImported => "monitors.imported", Change, Info;
    MonitorsExported => "monitors.exported", Change, Info;
    GroupCreated => "group.created", Change, Info;
    GroupUpdated => "group.updated", Change, Info;
    GroupDeleted => "group.deleted", Change, Warning;
    GroupPaused => "group.paused", Change, Info;
    GroupResumed => "group.resumed", Change, Info;
    GroupOffboardingStarted => "group.offboarding_started", Change, Warning;
    GroupOffboardingTakenBack => "group.offboarding_taken_back", Change, Info;
    GroupOffboarded => "group.offboarded", Change, Warning;
    ServiceDown => "service.down", Check, Error;
    ServiceRecovered => "service.recovered", Check, Info;
    ServiceCreated => "service.created", Change, Info;
    ServiceUpdated => "service.updated", Change, Info;
    ServiceDeleted => "service.deleted", Change, Warning;
    ServicePaused => "service.paused", Change, Info;
    ServiceResumed => "service.resumed", Change, Info;
    ServiceMuted => "service.muted", Change, Info;
    ServiceUnmuted => "service.unmuted", Change, Info;
    ServiceChecked => "service.checked", Change, Info;
    IncidentReported => "incident.reported", Change, Warning;
    IncidentClosed => "incident.closed", Change, Info;
    IncidentUpdatePosted => "incident.update_posted", Change, Info;
    IncidentUpdateDeleted => "incident.update_deleted", Change, Info;
    TagCreated => "tag.created", Change, Info;
    TagUpdated => "tag.updated", Change, Info;
    TagDeleted => "tag.deleted", Change, Warning;
    EnvironmentCreated => "environment.created", Change, Info;
    EnvironmentUpdated => "environment.updated", Change, Info;
    EnvironmentDeleted => "environment.deleted", Change, Warning;
    ConfigurationApplied => "configuration.applied", Change, Info;
    StatusPageCreated => "status_page.created", Change, Info;
    StatusPageUpdated => "status_page.updated", Change, Info;
    StatusPageDeleted => "status_page.deleted", Change, Warning;
    SubscriptionsEnabled => "status_page.subscriptions_enabled", Change, Info;
    SubscriptionsDisabled => "status_page.subscriptions_disabled", Change, Info;
    SubscriberRemoved => "status_page.subscriber_removed", Change, Info;
    AnnouncementCreated => "announcement.created", Change, Info;
    AnnouncementUpdated => "announcement.updated", Change, Info;
    AnnouncementDeleted => "announcement.deleted", Change, Warning;
    SharedAnnouncementCreated => "shared_announcement.created", Change, Info;
    SharedAnnouncementUpdated => "shared_announcement.updated", Change, Info;
    SharedAnnouncementResolved => "shared_announcement.resolved", Change, Info;
    SharedAnnouncementReopened => "shared_announcement.reopened", Change, Info;
    SharedAnnouncementDeleted => "shared_announcement.deleted", Change, Warning;
    ChannelCreated => "channel.created", Change, Info;
    ChannelUpdated => "channel.updated", Change, Info;
    ChannelDeleted => "channel.deleted", Change, Warning;
    ChannelTested => "channel.tested", Change, Info;
    MaintenanceCreated => "maintenance.created", Change, Info;
    MaintenanceStarted => "maintenance.started", Change, Info;
    MaintenanceUpdated => "maintenance.updated", Change, Info;
    MaintenanceDeleted => "maintenance.deleted", Change, Warning;
    MaintenanceFinished => "maintenance.finished", Change, Info;
    MaintenanceExtended => "maintenance.extended", Change, Info;
    AutomationCreated => "automation.created", Change, Info;
    AutomationPublished => "automation.published", Change, Info;
    AutomationRestored => "automation.restored", Change, Info;
    AutomationEnabled => "automation.enabled", Change, Info;
    AutomationDisabled => "automation.disabled", Change, Warning;
    AutomationArchived => "automation.archived", Change, Warning;
    RuleCreated => "rule.created", Change, Info;
    RuleUpdated => "rule.updated", Change, Info;

    SignedIn => "auth.signed_in", Team, Info;
    SignInFailed => "auth.sign_in_failed", Team, Warning;
    SignedOut => "auth.signed_out", Team, Info;
    PasswordChanged => "auth.password_changed", Team, Info;
    PasswordReset => "auth.password_reset", Team, Warning;
    TwoFactorEnabled => "two_factor.enabled", Team, Info;
    TwoFactorDisabled => "two_factor.disabled", Team, Warning;
    TwoFactorReset => "two_factor.reset", Team, Warning;
    RecoveryCodesRegenerated => "two_factor.recovery_codes_regenerated", Team, Info;
    InvitationSent => "invitation.sent", Team, Info;
    InvitationResent => "invitation.resent", Team, Info;
    InvitationRevoked => "invitation.revoked", Team, Info;
    InvitationAccepted => "invitation.accepted", Team, Info;
    AdminCreated => "user.admin_created", Team, Warning;
    UserRoleChanged => "user.role_changed", Team, Warning;
    UserRemoved => "user.removed", Team, Warning;
    ApiKeyCreated => "api_key.created", Team, Info;
    ApiKeyRotated => "api_key.rotated", Team, Info;
    ApiKeyRevoked => "api_key.revoked", Team, Warning;
    ApiKeyExpiring => "api_key.expiring", Team, Warning;

    SetupCompleted => "setup.completed", System, Info;
    BackupCreated => "backup.created", System, Info;
    BackupFailed => "backup.failed", System, Error;
    BackupRestored => "backup.restored", System, Warning;
    BackupDownloaded => "backup.downloaded", System, Warning;
    BackupSettingsUpdated => "backup.settings_updated", System, Info;
    RecoveryKeyRevealed => "backup.recovery_key_revealed", System, Warning;
    InstallationActivated => "installation.activated", System, Warning;
    InstallationStoodBy => "installation.stood_by", System, Warning;
    InstallationRetired => "installation.retired", System, Warning;
    MovePrepared => "move.prepared", System, Warning;
    MoveConnected => "move.connected", System, Warning;
    MoveKeySent => "move.key_sent", System, Warning;
    MoveSecretsSent => "move.secrets_sent", System, Warning;
    MoveHandedOver => "move.handed_over", System, Warning;
    MoveCompleted => "move.completed", System, Warning;
    MoveCancelled => "move.cancelled", System, Warning;
    MoveExpired => "move.expired", System, Info;
    MoveCodeRevoked => "move.code_revoked", System, Error;
    MoveCopied => "move.copied", System, Warning;
    MoveTakenOver => "move.taken_over", System, Warning;
    MoveClosed => "move.closed", System, Info;
    MailSettingsUpdated => "mail.settings_updated", System, Info;
    MailSettingsRemoved => "mail.settings_removed", System, Warning;
    MailTested => "mail.tested", System, Info;
    MailFailed => "mail.failed", System, Error;
    MailBounced => "mail.bounced", System, Warning;
    MailComplained => "mail.complained", System, Warning;
    MailWebhookSet => "mail.webhook_set", System, Info;
    MailWebhookRemoved => "mail.webhook_removed", System, Warning;
    LogDownloaded => "log.downloaded", System, Info;
    AlertingSettingsUpdated => "alerting.settings_updated", System, Info;
}

/// Who an entry is attributed to.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Actor {
    kind: ActorKind,
    id: Option<Uuid>,
    name: Option<String>,
    ip: Option<IpAddr>,
}

impl Actor {
    pub fn user(user: &User, ip: IpAddr) -> Self {
        Self {
            kind: ActorKind::User,
            id: Some(user.id),
            name: Some(user.name.clone()),
            ip: Some(ip),
        }
    }

    pub fn api_key(key: &ApiKey, ip: IpAddr) -> Self {
        Self {
            kind: ActorKind::ApiKey,
            id: Some(key.id),
            name: Some(key.name.clone()),
            ip: Some(ip),
        }
    }

    pub fn system() -> Self {
        Self {
            kind: ActorKind::System,
            id: None,
            name: None,
            ip: None,
        }
    }

    /// Someone who is not signed in, known only by where they came from.
    pub fn unknown(ip: IpAddr) -> Self {
        Self {
            kind: ActorKind::Unknown,
            id: None,
            name: None,
            ip: Some(ip),
        }
    }

    /// Makes this the actor of every entry recorded during the rest of the request.
    pub fn remember(&self) {
        context::add_hidden(ACTOR, self);
    }

    fn current() -> Option<Self> {
        context::get_hidden(ACTOR)
    }
}

/// The name of the person or API key behind the current request.
pub fn actor_name() -> Option<String> {
    Actor::current().and_then(|actor| actor.name)
}

/// Something an entry can be about. The name is copied into the entry, so it still reads right
/// after the subject is renamed or deleted.
pub trait Subject {
    const KIND: &'static str;

    fn subject_id(&self) -> Uuid;
    fn subject_name(&self) -> &str;
}

macro_rules! subjects {
    ($($model:ty => $kind:literal, $name:ident;)+) => {
        $(impl Subject for $model {
            const KIND: &'static str = $kind;

            fn subject_id(&self) -> Uuid {
                self.id
            }

            fn subject_name(&self) -> &str {
                &self.$name
            }
        })+
    };
}

subjects! {
    Monitor => "monitor", name;
    MonitorGroup => "group", name;
    Service => "service", name;
    MonitorEnvironment => "environment", name;
    Tag => "tag", name;
    StatusPage => "status_page", name;
    Announcement => "announcement", title;
    SharedAnnouncement => "shared_announcement", title;
    NotificationChannel => "channel", name;
    MaintenanceWindow => "maintenance", title;
    User => "user", name;
    Invitation => "invitation", email;
    ApiKey => "api_key", name;
    Flow => "automation", name;
}

#[must_use = "an entry is only written once it is awaited"]
pub struct Entry {
    event: Event,
    actor: Option<Actor>,
    subject: Option<(&'static str, Uuid, String)>,
    context: Map<String, Value>,
}

impl Entry {
    pub fn on<S: Subject>(mut self, subject: &S) -> Self {
        self.subject = Some((S::KIND, subject.subject_id(), subject.subject_name().to_owned()));
        self
    }

    /// Attributes the entry to someone other than whoever made the request, such as the person signing in.
    pub fn by(mut self, actor: Actor) -> Self {
        self.actor = Some(actor);
        self
    }

    /// For what the app does or notices itself. A queued job carries the context of the request that
    /// dispatched it, so without this a check someone started by hand would blame them for the outage it finds.
    pub fn by_system(self) -> Self {
        self.by(Actor::system())
    }

    /// Adds a detail. Pass plain facts picked for the occasion, never a whole model or request:
    /// those carry tokens, webhook addresses and passwords.
    pub fn with(mut self, key: &str, value: impl Serialize) -> Self {
        self.context
            .insert(key.to_owned(), serde_json::to_value(value).unwrap_or(Value::Null));
        self
    }

    async fn save(self) -> laravel::Result<()> {
        let actor = self.actor.clone().or_else(Actor::current).unwrap_or_else(Actor::system);
        let is_system = actor.kind == ActorKind::System;

        match self.write(actor).await {
            // The log must never stand in the way of monitoring, alerting or a backup.
            Err(error) if is_system => {
                laravel::report(error);
                Ok(())
            }
            result => result,
        }
    }

    async fn write(self, actor: Actor) -> laravel::Result<()> {
        let category = self.event.category();
        let context = fitted(self.context);
        let (subject_kind, subject_id, subject_name) = match self.subject {
            Some((kind, id, name)) => (Some(kind.to_owned()), Some(id), Some(name)),
            None => (None, None, None),
        };
        // Addresses are personal data; they are only worth keeping where they help tell who signed in.
        let ip = actor
            .ip
            .filter(|_| category == LogCategory::Team)
            .map(|ip| ip.to_string());

        let entry = create!(LogEntry {
            level: self.event.level(),
            category,
            event: self.event.key(),
            actor_kind: actor.kind,
            actor_id: actor.id,
            actor_name: actor.name,
            subject_kind,
            subject_id,
            subject_name,
            ip,
            context,
            created_at: laravel::now(),
        })
        .await?;

        // The same entry on the server log, for whoever ships that to a log service of their own.
        tracing::info!(
            target: "uppybase::log",
            event = entry.event,
            level = ?entry.level,
            category = ?entry.category,
            actor.kind = ?entry.actor_kind,
            actor.id = entry.actor_id.map(|id| id.to_string()),
            actor.name = entry.actor_name,
            subject.kind = entry.subject_kind,
            subject.id = entry.subject_id.map(|id| id.to_string()),
            subject.name = entry.subject_name,
            context = %entry.context,
            "{}",
            entry.event,
        );

        Ok(())
    }
}

/// Cuts details down to size: long text is shortened first, and if that is not enough only the
/// short facts stay, such as how many monitors it was about.
fn fitted(mut context: Map<String, Value>) -> Value {
    let fits =
        |context: &Map<String, Value>| serde_json::to_string(context).is_ok_and(|json| json.len() <= CONTEXT_LIMIT);

    for value in context.values_mut() {
        if let Value::String(text) = value
            && text.chars().count() > TEXT_LIMIT
        {
            *text = text.chars().take(TEXT_LIMIT).chain(['…']).collect();
        }
    }

    if !fits(&context) {
        context.retain(|_, value| !value.is_array() && !value.is_object() && value.to_string().len() <= 100);
        context.insert("truncated".to_owned(), Value::Bool(true));
    }

    match fits(&context) {
        true => Value::Object(context),
        false => json!({ "truncated": true }),
    }
}

impl IntoFuture for Entry {
    type Output = laravel::Result<()>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(self.save())
    }
}
