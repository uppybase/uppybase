use laravel::db;
use laravel::model::model;
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

/// Something sent to everyone who subscribed to a status page at that moment.
#[model(table = "page_mails")]
pub struct PageMail {
    pub id: Uuid,
    pub status_page_id: Uuid,
    pub kind: PageMailKind,
    pub subject: String,
    pub body: Option<String>,
    /// The monitors and services it names, as the page called them.
    pub names: Option<PageMailNames>,
    pub announcement_id: Option<Uuid>,
    pub incident_message_id: Option<Uuid>,
    /// How many people it was meant for.
    pub recipients: i32,
    pub created_at: Timestamp,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, db::Json)]
pub struct PageMailNames(pub Vec<String>);

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum PageMailKind {
    Announcement,
    /// A public update about an open incident at a service.
    Update,
    Outage,
    Recovery,
}

/// One mailing to one subscriber.
#[model]
pub struct PageMailDelivery {
    pub id: Uuid,
    pub page_mail_id: Uuid,
    pub page_subscriber_id: Option<Uuid>,
    pub status: PageMailStatus,
    pub created_at: Timestamp,
    pub queued_at: Option<Timestamp>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum PageMailStatus {
    /// Until there is room within what may be sent per minute.
    Waiting,
    Queued,
    /// Taken by a job. It never goes back from here by itself: the email may have left already.
    Sending,
    Sent,
    Failed,
    /// Not worth sending any more: they unsubscribed, or what it says was taken back.
    Skipped,
}
