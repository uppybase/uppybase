use laravel::model::model;
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

use crate::models::MailProvider;

/// One email as it was handed to a provider, and what became of it. What it said is never kept: an email can hold a
/// link that resets a password.
#[model(table = "mail_messages")]
pub struct MailMessage {
    /// The reference all attempts at this email share.
    pub id: Uuid,
    pub kind: MailKind,
    pub provider: MailProvider,
    /// The provider's own id for it, which its webhooks name.
    pub provider_id: Option<String>,
    /// Empty once a subscriber left.
    pub recipient: Option<String>,
    pub subject: String,
    pub status: MailStatus,
    pub error: Option<String>,
    pub attempts: i32,
    pub alert_delivery_id: Option<Uuid>,
    pub page_mail_delivery_id: Option<Uuid>,
    pub created_at: Timestamp,
    pub last_attempt_at: Timestamp,
    pub sent_at: Option<Timestamp>,
    pub delivered_at: Option<Timestamp>,
    pub failed_at: Option<Timestamp>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum MailKind {
    Alert,
    PageNews,
    SubscriptionConfirmation,
    PasswordReset,
    Invitation,
    /// A warning to the admins, such as a backup that failed.
    AdminNotice,
    Test,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum MailStatus {
    /// Handed to the provider, which has not answered yet.
    Sending,
    /// Failed for now; another attempt follows.
    Retrying,
    /// Refused for good, or given up on.
    Failed,
    /// The provider sends nothing to this address.
    Suppressed,
    Sent,
    /// The recipient's server does not take it yet.
    Delayed,
    /// The recipient's server took it. That says nothing about the inbox or the spam folder.
    Delivered,
    Bounced,
    /// The recipient reported it as spam.
    Complained,
}

impl MailStatus {
    const ALL: [MailStatus; 9] = [
        MailStatus::Sending,
        MailStatus::Retrying,
        MailStatus::Failed,
        MailStatus::Suppressed,
        MailStatus::Sent,
        MailStatus::Delayed,
        MailStatus::Delivered,
        MailStatus::Bounced,
        MailStatus::Complained,
    ];

    /// What a provider has not accepted, so a new attempt starts over.
    pub const UNACCEPTED: [MailStatus; 4] = [
        MailStatus::Sending,
        MailStatus::Retrying,
        MailStatus::Failed,
        MailStatus::Suppressed,
    ];

    /// How far along an email is. Webhooks arrive late, twice and out of order, so only one that says the email got
    /// further counts.
    fn rank(self) -> u8 {
        match self {
            MailStatus::Sending | MailStatus::Retrying => 0,
            MailStatus::Failed | MailStatus::Suppressed => 1,
            MailStatus::Sent => 2,
            MailStatus::Delayed => 3,
            MailStatus::Delivered => 4,
            MailStatus::Bounced => 5,
            MailStatus::Complained => 6,
        }
    }

    pub fn earlier(self) -> Vec<MailStatus> {
        Self::ALL
            .into_iter()
            .filter(|status| status.rank() < self.rank())
            .collect()
    }
}
