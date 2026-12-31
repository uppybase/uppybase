//! What ties a record to the script or tool that keeps it: a key that tool chose, and its name.

use laravel::db::{self, AssertSqlSafe, col};
use laravel::errors::Status;
use laravel::model::Model;
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::validation::{Field, RuleError, Sometimes, ValidationRule, invalid};
use serde::Serialize;

use crate::actions::logs::{self, Event, Subject};
use crate::models::ManagedBy;

/// What the API answers with when a key belongs to something else.
#[derive(Debug, thiserror::Error, Status)]
#[error("The key {key} is already in use.")]
#[status(409)]
pub struct KeyTaken {
    pub key: String,
    /// What has the key.
    pub id: Uuid,
}

/// The rule for a key. It has no slash and starts with a letter or digit, so it fits in an address as it is.
pub struct Key;

impl ValidationRule for Key {
    async fn validate(&self, field: &Field<'_>) -> Result<(), RuleError> {
        match field.value.and_then(|value| value.as_str()) {
            Some(key) if is_key(key) => Ok(()),
            _ => Err(field.reject(PROBLEM)),
        }
    }
}

pub const PROBLEM: &str = "A key has at most 128 characters, starts with a letter or digit, and holds letters, digits, dots, dashes, underscores and colons.";

pub fn is_key(key: &str) -> bool {
    key.len() <= 128
        && key.starts_with(|first: char| first.is_ascii_alphanumeric())
        && key
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._:-".contains(&byte))
}

/// What a request says about who keeps the record. `None` keeps what is stored and `Some(None)` clears it.
#[derive(Clone, Debug, Default)]
pub struct Identity {
    pub key: Option<Option<String>>,
    pub managed_by: Option<Option<ManagedBy>>,
}

impl Identity {
    pub fn new(key: &Sometimes<Option<String>>, managed_by: &Sometimes<Option<ManagedBy>>) -> Self {
        Self {
            key: key.present().cloned(),
            managed_by: managed_by.present().cloned(),
        }
    }

    /// The same for the record at `key`, which the body may repeat but not change: sent again, the request would make a
    /// second record.
    pub fn at(self, key: &str) -> laravel::Result<Self> {
        if !is_key(key) {
            invalid!(key => PROBLEM);
        }

        if self.key.as_ref().is_some_and(|sent| sent.as_deref() != Some(key)) {
            invalid!(key => "The key differs from the one in the address. Leave it out, or change it at the id.");
        }

        Ok(Self {
            key: Some(Some(key.to_owned())),
            ..self
        })
    }

    /// The key these settings ask for, when they do.
    pub fn asked(&self) -> Option<String> {
        self.key.clone().flatten()
    }

    pub fn key_or(&self, stored: Option<&String>) -> Option<String> {
        self.key.clone().unwrap_or_else(|| stored.cloned())
    }

    pub fn managed_by_or(&self, stored: Option<&ManagedBy>) -> Option<ManagedBy> {
        self.managed_by.clone().unwrap_or_else(|| stored.cloned())
    }

    /// Makes sure nothing else has the key these settings ask for, until this transaction ends. A record that keeps its
    /// key has nothing to claim.
    pub async fn claim<M: Model<Key = Uuid>>(&self, stored: Option<&String>) -> laravel::Result<()> {
        let Some(Some(key)) = self.key.as_ref().filter(|key| key.as_ref() != stored) else {
            return Ok(());
        };

        match reserve::<M>(key).await? {
            Some(id) => Err(KeyTaken { key: key.clone(), id }.into()),
            None => Ok(()),
        }
    }
}

/// What has this key. Everyone else who asks for the same key waits until this transaction ends, so of two that would
/// both create it the second finds what the first made.
pub async fn reserve<M: Model<Key = Uuid>>(key: &str) -> laravel::Result<Option<Uuid>> {
    let name = format!("{}:{key}", M::META.table);
    db::query!("SELECT pg_advisory_xact_lock(hashtextextended({name}, 0))::text")
        .select()
        .await?;

    find::<M>(key).await
}

pub async fn find<M: Model<Key = Uuid>>(key: &str) -> laravel::Result<Option<Uuid>> {
    db::table(M::META.table).filter(col("key").eq(key)).value("id").await
}

/// Answers that the key is taken when saving ran into the unique index. A configuration that is applied makes many records
/// and reserves none of their keys, so one can turn up after this looked. Ask outside the transaction that failed.
pub async fn or_taken<M: Model<Key = Uuid>, T>(saved: laravel::Result<T>, key: Option<&str>) -> laravel::Result<T> {
    let (error, key) = match (saved, key) {
        (Err(error), Some(key)) if db::is_unique_violation(&error) => (error, key),
        (saved, _) => return saved,
    };

    match find::<M>(key).await? {
        Some(id) => Err(KeyTaken {
            key: key.to_owned(),
            id,
        }
        .into()),
        None => Err(error),
    }
}

/// Keeps others from changing the row until this transaction ends. Rows that refer to it can still be added, or a
/// service that takes in a monitor would wait for whoever saves that monitor.
pub async fn hold<M: Model<Key = Uuid>>(id: Uuid) -> laravel::Result<()> {
    let table = M::META.table;
    let sql = format!("SELECT id::text FROM {table} WHERE id = '{id}' FOR NO KEY UPDATE");
    let row = db::default_connection()?.query(AssertSqlSafe(sql)).select_one().await?;

    laravel::abort_if(row.is_none(), 404)
}

/// The same for many rows, always in the same order, so two who hold some of the same never wait for each other.
pub async fn hold_all<M: Model<Key = Uuid>>(ids: &[Uuid]) -> laravel::Result<()> {
    hold_rows::<M>(ids, "FOR NO KEY UPDATE").await
}

/// Also keeps others from adding rows that refer to these, for rows that are about to be deleted because nobody uses them.
pub async fn hold_all_alone<M: Model<Key = Uuid>>(ids: &[Uuid]) -> laravel::Result<()> {
    hold_rows::<M>(ids, "FOR UPDATE").await
}

async fn hold_rows<M: Model<Key = Uuid>>(ids: &[Uuid], strength: &str) -> laravel::Result<()> {
    if ids.is_empty() {
        return Ok(());
    }

    let table = M::META.table;
    let ids: Vec<String> = ids.iter().map(|id| format!("'{id}'")).collect();
    let sql = format!(
        "SELECT id::text FROM {table} WHERE id IN ({}) ORDER BY id {strength}",
        ids.join(",")
    );
    db::default_connection()?.query(AssertSqlSafe(sql)).select().await?;

    Ok(())
}

/// What came of saving a record.
#[derive(Debug)]
pub enum Saved<T> {
    Created(T),
    /// With the names of the fields that differ, where those are known.
    Updated(T, Vec<String>),
    /// It already was as the settings say, so nothing was written.
    Unchanged(T),
}

impl<T> Saved<T> {
    pub fn updated(record: T, is_changed: bool) -> Self {
        match is_changed {
            true => Saved::Updated(record, Vec::new()),
            false => Saved::Unchanged(record),
        }
    }

    /// Says which fields changed, for the log. Without any, nothing did.
    pub fn changed(record: T, fields: Vec<String>) -> Self {
        match fields.is_empty() {
            true => Saved::Unchanged(record),
            false => Saved::Updated(record, fields),
        }
    }

    pub fn is_unchanged(&self) -> bool {
        matches!(self, Saved::Unchanged(_))
    }

    pub fn record(&self) -> &T {
        match self {
            Saved::Created(record) | Saved::Updated(record, _) | Saved::Unchanged(record) => record,
        }
    }

    pub fn into_inner(self) -> T {
        match self {
            Saved::Created(record) | Saved::Updated(record, _) | Saved::Unchanged(record) => record,
        }
    }

    pub fn status(&self) -> StatusCode {
        match self {
            Saved::Created(_) => StatusCode::CREATED,
            _ => StatusCode::OK,
        }
    }
}

impl<T: Subject> Saved<T> {
    /// Records what was done; what changed nothing leaves no trace.
    pub async fn log(&self, created: Event, updated: Event) -> laravel::Result<()> {
        match self {
            Saved::Created(record) => logs::record(created).on(record).await,
            Saved::Updated(record, fields) => {
                let entry = logs::record(updated).on(record);

                match fields.is_empty() {
                    true => entry.await,
                    false => entry.with("fields", fields).await,
                }
            }
            Saved::Unchanged(_) => Ok(()),
        }
    }
}

/// The names of the fields in which two versions of a record differ. Never their values: some of those are secret.
macro_rules! differing {
    ($before:expr, $after:expr, [$($field:ident),+ $(,)?]) => {{
        let mut fields: Vec<String> = Vec::new();
        $(if $before.$field != $after.$field {
            fields.push(stringify!($field).trim_end_matches("_id").to_owned());
        })+

        fields
    }};
}

pub(crate) use differing;

/// The same for the parts of something kept in one column, such as what a monitor checks. One of another type has
/// nothing to compare, so then only its type is named.
pub fn differing_parts(before: &impl Serialize, after: &impl Serialize) -> laravel::Result<Vec<String>> {
    let (before, after) = (serde_json::to_value(before)?, serde_json::to_value(after)?);

    if before["type"] != after["type"] {
        return Ok(vec!["type".to_owned()]);
    }

    let mut names: Vec<String> = [&before, &after]
        .iter()
        .filter_map(|value| value.as_object())
        .flat_map(|parts| parts.keys().cloned())
        .collect();
    names.sort();
    names.dedup();
    names.retain(|name| before[name.as_str()] != after[name.as_str()]);

    Ok(names)
}
