use laravel::crypt::Encrypted;
use laravel::db;
use laravel::model::{Faker, IntoCreate, create, factory, model};
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::tz::TimeZone;
use laravel::time::{Timestamp, civil};
use serde::{Deserialize, Serialize};

use crate::models::DayOfWeek;

/// One dump of the database on one destination.
#[model]
pub struct Backup {
    pub id: Uuid,
    pub destination: BackupDestination,
    pub status: BackupStatus,
    /// Where the dump is, relative to the local disk's root or to the bucket.
    pub path: String,
    pub size_bytes: Option<i64>,
    pub error: Option<String>,
    pub started_at: Option<Timestamp>,
    pub finished_at: Option<Timestamp>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum BackupDestination {
    Local,
    S3,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum BackupStatus {
    Pending,
    Running,
    Completed,
    Failed,
}

impl BackupDestination {
    pub fn label(self) -> &'static str {
        match self {
            BackupDestination::Local => "local disk",
            BackupDestination::S3 => "S3",
        }
    }
}

impl Backup {
    pub fn is_unfinished(&self) -> bool {
        matches!(self.status, BackupStatus::Pending | BackupStatus::Running)
    }

    /// The name a downloaded dump is saved under.
    pub fn file_name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or(&self.path)
    }
}

/// How backups are made. There is one row, created with the defaults the first time it is asked for.
#[model(table = "backup_settings")]
pub struct BackupSettings {
    pub id: i64,
    #[default]
    pub frequency: BackupFrequency,
    /// The local time of day a scheduled backup starts, as `HH:MM`.
    #[default]
    pub run_at: String,
    /// The day a weekly backup is made on.
    #[default]
    pub weekday: DayOfWeek,
    /// The IANA time zone `run_at` and `weekday` are read in.
    #[default]
    pub timezone: String,
    /// How many completed backups each destination keeps.
    #[default]
    pub keep: i32,
    #[default]
    pub local_enabled: bool,
    /// Holds the bucket's access keys, so it is encrypted at rest and never serialized.
    #[serde(skip)]
    pub s3: Option<Encrypted<S3Config>>,
    /// The schedule has been acted on up to this moment, so a slot before it is never run again.
    pub scheduled_through: Option<Timestamp>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum BackupFrequency {
    Off,
    Daily,
    Weekly,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, db::Json)]
pub struct S3Config {
    pub bucket: String,
    pub region: String,
    /// The endpoint of an S3-compatible service other than AWS.
    pub endpoint: Option<String>,
    pub access_key_id: String,
    pub secret_access_key: String,
    /// Some S3-compatible services, such as MinIO, need the bucket in the path instead of the host.
    pub path_style: bool,
}

impl BackupSettings {
    pub async fn current() -> laravel::Result<Self> {
        match Self::query().order_by(Self::id.asc()).first().await? {
            Some(settings) => Ok(settings),
            None => create!(BackupSettings {}).await,
        }
    }

    pub fn destinations(&self) -> Vec<BackupDestination> {
        let mut destinations = Vec::new();

        if self.local_enabled {
            destinations.push(BackupDestination::Local);
        }

        if self.s3.is_some() {
            destinations.push(BackupDestination::S3);
        }

        destinations
    }

    /// Whether a scheduled backup should start at `at`: its latest slot has passed and was not acted on yet.
    pub fn is_due(&self, at: Timestamp) -> bool {
        self.latest_slot(at)
            .is_some_and(|slot| self.scheduled_through.is_none_or(|through| slot > through))
    }

    /// The most recent moment the schedule asked for a backup, at or before `at`.
    pub fn latest_slot(&self, at: Timestamp) -> Option<Timestamp> {
        if self.frequency == BackupFrequency::Off {
            return None;
        }

        let zone = TimeZone::get(&self.timezone).unwrap_or(TimeZone::UTC);
        let time: civil::Time = self.run_at.parse().ok()?;
        let today = zone.to_datetime(at).date();

        (0..=7)
            .filter_map(|days_ago: i64| today.checked_sub(days_ago.days()).ok())
            .filter(|date| self.frequency == BackupFrequency::Daily || date.weekday() == self.weekday.weekday())
            // A time skipped by a DST change moves forward with the clocks, and a repeated one takes its first instance...
            .filter_map(|date| zone.to_timestamp(date.to_datetime(time)).ok())
            .find(|slot| *slot <= at)
    }
}

#[factory(Backup)]
pub struct BackupFactory;

impl BackupFactory {
    fn definition(_fake: &mut Faker) -> impl IntoCreate<Backup> {
        let now = laravel::now();

        create!(Backup {
            destination: BackupDestination::Local,
            status: BackupStatus::Completed,
            path: format!("backups/uppybase-{}.dump", Uuid::new_v4()),
            size_bytes: Some(1024),
            started_at: Some(now.timestamp()),
            finished_at: Some(now.timestamp()),
        })
    }

    pub fn on(self, destination: BackupDestination) -> Self {
        self.state(move |backup, _| backup.destination(destination))
    }
}
