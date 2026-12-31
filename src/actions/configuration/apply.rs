use std::collections::HashSet;
use std::time::{Duration, Instant};

use laravel::model::Model;
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::{db, task};
use serde_json::Value;

use super::document::{Document, Kind};
use super::fields::Problems;
use super::item::Purpose;
use super::plan::{Action, Plan};
use super::snapshot::Snapshot;
use super::write;
use super::{Answer, Refusal};
use crate::actions::logs::{self, Event};
use crate::actions::{identity, names, status_pages};
use crate::jobs::ForgetStatusPages;
use crate::models::{MaintenanceWindow, ManagedBy, Monitor, NotificationChannel, Service, StatusPage};

/// How long to wait for someone else who applies the same configuration.
const PATIENCE: Duration = Duration::from_secs(5);

/// Works out what applying the document would do. A key that may only read is told of no difference in a secret, as it
/// could find the secret by guessing.
pub async fn preview(sent: &[u8], may_compare_secrets: bool) -> laravel::Result<Answer> {
    let purpose = match may_compare_secrets {
        true => Purpose::Preview,
        false => Purpose::PreviewBlind,
    };
    let document = read(sent, purpose).await?;
    let plan = plan(&document, purpose).await?;
    let fingerprint = plan.fingerprint()?;

    Ok(Answer::new(plan, fingerprint, false))
}

/// Makes the installation as the document says, all of it or nothing. The windows it makes are of the API key that asks.
pub async fn apply(sent: &[u8], api_key_id: Option<Uuid>) -> laravel::Result<Answer> {
    let document = read(sent, Purpose::Apply).await?;
    let applied = db::transaction_with_attempts(2, async |_| Box::pin(carry_out(&document, api_key_id)).await).await;

    if applied
        .as_ref()
        .is_ok_and(|answer| answer.changed && shows_to_visitors(&document))
    {
        status_pages::forget_everything().await?;
    }

    applied.map_err(|error| {
        if db::is_unique_violation(&error) {
            let message =
                "Something else took a key of this document while it was applied. Nothing was changed; try again.";

            return Refusal::conflict("key_taken", message).into();
        }
        if db::is_foreign_key_violation(&error) {
            let message =
                "Something this document refers to was deleted while it was applied. Nothing was changed; try again.";

            return Refusal::conflict("conflict", message).into();
        }

        error
    })
}

/// Reads the document and says all that is wrong with it, also what shows only next to what is stored.
async fn read(sent: &[u8], purpose: Purpose) -> laravel::Result<Document> {
    let Ok(sent) = serde_json::from_slice::<Value>(sent) else {
        return Err(Refusal::not_json().into());
    };
    let problems = Problems::default();
    let document = match Document::read(&sent, &problems) {
        Ok(document) => document,
        Err(why) => return Err(Refusal::unreadable(&why, problems.into_inner()).into()),
    };

    if problems.is_empty() {
        return Ok(document);
    }

    let snapshot = Box::pin(Snapshot::load(&document)).await?;
    Plan::make(&document, snapshot, purpose, &problems)?;

    Err(Refusal::invalid(problems.into_inner()).into())
}

async fn plan(document: &Document, purpose: Purpose) -> laravel::Result<Plan> {
    let snapshot = Box::pin(Snapshot::load(document)).await?;
    let problems = Problems::default();
    let (plan, conflicts) = Plan::make(document, snapshot, purpose, &problems)?;

    if !problems.is_empty() {
        return Err(Refusal::invalid(problems.into_inner()).into());
    }
    if !conflicts.is_empty() {
        return Err(Refusal::in_the_way(conflicts).into());
    }

    Ok(plan)
}

async fn carry_out(document: &Document, api_key_id: Option<Uuid>) -> laravel::Result<Answer> {
    wait_for_others(&document.managed_by).await?;

    let mut plan = Box::pin(held(document)).await?;
    let fingerprint = plan.fingerprint()?;

    if !plan.has_work() {
        // Whoever lost the answer sends the same again, with the fingerprint of what is done by now...
        return Ok(Answer::new(plan, fingerprint, true));
    }
    if document
        .options
        .expect
        .as_ref()
        .is_some_and(|expected| *expected != fingerprint)
    {
        return Err(Refusal::plan_changed(fingerprint).into());
    }

    Box::pin(write::write(&mut plan, api_key_id)).await?;

    if shows_to_visitors(document) {
        ForgetStatusPages.dispatch().await?;
    }

    let summary = plan.summary();
    logs::record(Event::ConfigurationApplied)
        .with("tool", &document.managed_by.tool)
        .with("scope", &document.managed_by.scope)
        .with("created", summary.create)
        .with("updated", summary.update)
        .with("pruned", summary.prune)
        .with("count", summary.create + summary.update + summary.prune)
        .await?;

    Ok(Answer::new(plan, fingerprint, true))
}

/// Whether visitors may read something else on a status page once this is done.
fn shows_to_visitors(document: &Document) -> bool {
    document.manages(Kind::StatusPage) || document.manages(Kind::MaintenanceWindow)
}

/// Only one at a time applies a configuration, until this transaction ends.
async fn wait_for_others(managed_by: &ManagedBy) -> laravel::Result<()> {
    let name = format!(
        "apply:{}/{}",
        managed_by.tool,
        managed_by.scope.as_deref().unwrap_or_default()
    );
    let started_at = Instant::now();

    loop {
        let is_ours = db::query!("SELECT pg_try_advisory_xact_lock(hashtextextended({name}, 0))")
            .scalar::<bool>()
            .await?;

        if is_ours == Some(true) {
            return Ok(());
        }
        if started_at.elapsed() >= PATIENCE {
            return Err(Refusal::busy().into());
        }

        task::sleep(100.milliseconds()).await;
    }
}

/// The plan, once nobody else can change what it changes. Someone may have just before that, so it is made anew until it
/// is about nothing that is not held.
async fn held(document: &Document) -> laravel::Result<Plan> {
    let mut held = Held::default();

    loop {
        let plan = Box::pin(plan(document, Purpose::Apply)).await?;

        if !Box::pin(held.hold_all_of(&plan)).await? {
            return Ok(plan);
        }
    }
}

/// What nobody else can change until this transaction ends.
#[derive(Default)]
struct Held {
    shared: HashSet<Uuid>,
    /// Those that nobody can refer to either.
    alone: HashSet<Uuid>,
    has_names: bool,
}

impl Held {
    /// Says whether there was anything that was not held yet. The kinds come in the order in which everyone holds them.
    async fn hold_all_of(&mut self, plan: &Plan) -> laravel::Result<bool> {
        let ids = |updates: Vec<Uuid>, kind, off| [updates, plan.ids(kind, off)].concat();
        let monitors = plan.monitors.update.iter().map(|update| update.stored.id).collect();
        let channels = plan.channels.update.iter().map(|update| update.stored.id).collect();
        let deleted = |kind| plan.ids(kind, Action::Delete);

        let mut is_new = self
            .hold::<Monitor>(ids(monitors, Kind::Monitor, Action::Pause), deleted(Kind::Monitor))
            .await?;
        let services: Vec<Uuid> = plan
            .services
            .update
            .iter()
            .map(|update| update.stored.service.id)
            .collect();
        is_new |= self.hold::<Service>(services, deleted(Kind::Service)).await?;
        let pages = plan.pages.update.iter().map(|update| update.stored.page.id).collect();
        is_new |= self
            .hold::<StatusPage>(
                ids(pages, Kind::StatusPage, Action::Unpublish),
                deleted(Kind::StatusPage),
            )
            .await?;
        is_new |= self
            .hold::<NotificationChannel>(
                ids(channels, Kind::NotificationChannel, Action::Disable),
                deleted(Kind::NotificationChannel),
            )
            .await?;

        let windows = plan
            .windows
            .update
            .iter()
            .map(|update| update.stored.window.id)
            .collect();
        is_new |= self
            .hold::<MaintenanceWindow>(windows, deleted(Kind::MaintenanceWindow))
            .await?;

        // Names come after the rows that will go by them...
        let takes_names = !plan.labels.is_empty() || !plan.services.is_empty() || !plan.pages.is_empty();
        if takes_names && !self.has_names {
            names::lock().await?;
            self.has_names = true;
            is_new = true;
        }

        Ok(is_new)
    }

    async fn hold<M: Model<Key = Uuid>>(&mut self, changed: Vec<Uuid>, deleted: Vec<Uuid>) -> laravel::Result<bool> {
        let changed: Vec<Uuid> = changed.into_iter().filter(|id| self.shared.insert(*id)).collect();
        let deleted: Vec<Uuid> = deleted.into_iter().filter(|id| self.alone.insert(*id)).collect();
        identity::hold_all::<M>(&changed).await?;
        identity::hold_all_alone::<M>(&deleted).await?;

        Ok(!changed.is_empty() || !deleted.is_empty())
    }
}
