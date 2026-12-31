//! What is stored as a document that says the same, for whoever starts to keep it in a file.

use std::collections::{HashMap, HashSet};

use laravel::db;
use laravel::str::Uuid;
use serde::Serialize;
use serde_json::{Map, Value, json};

use super::document::{Kind, VERSION};
use super::monitors::{INTERVAL, RETRIES, RETRY_INTERVAL, TIMEOUT};
use super::snapshot::{Phase, Record, Snapshot};
use crate::actions::coverage::Described;
use crate::actions::monitor_changes;
use crate::actions::notification_channels::{self, STANDARD_ATTEMPTS, STANDARD_LIMIT};
use crate::actions::page_services::Placement;
use crate::actions::{coverage, identity, maintenance, services, status_pages};
use crate::models::{ChannelKind, Impact, ManagedBy, NotificationChannel, PageTheme, Probe, ProbeKind, RoleKind};

/// Whose records to tell.
#[derive(Clone, Debug)]
pub enum Whose {
    /// Those of one configuration.
    Kept(ManagedBy),
    /// Those that nothing keeps.
    Unmanaged,
}

#[derive(Debug, Serialize)]
pub struct Export {
    pub document: Value,
    /// What the document cannot say.
    pub notes: Vec<Note>,
}

#[derive(Debug, Serialize)]
pub struct Note {
    pub kind: Kind,
    pub key: String,
    pub code: &'static str,
    pub message: String,
}

type Fields = Map<String, Value>;

/// Tells these records, in the order in which a document has them.
pub async fn export(whose: Whose, kinds: &[Kind]) -> laravel::Result<Export> {
    let snapshot = Box::pin(Snapshot::of(&whose, kinds)).await?;
    let mut exporter = Exporter::new(&whose, kinds, &snapshot, &hidden_keys().await?);
    let mut document = Fields::new();
    document.insert("version".to_owned(), json!(VERSION));
    if let Whose::Kept(managed_by) = &whose {
        let scope = managed_by
            .scope
            .as_ref()
            .map(|scope| ("scope".to_owned(), json!(scope)));
        let tool = ("tool".to_owned(), json!(managed_by.tool));

        document.insert("managed_by".to_owned(), [tool].into_iter().chain(scope).collect());
    }

    let windows = snapshot.windows.values().map(|stored| stored.window.clone());
    exporter.selectors = coverage::describe(&windows.collect::<Vec<_>>()).await?;

    for kind in Kind::ALL {
        let mut items = Vec::new();

        for (record, key) in exporter.exported.remove(&kind).unwrap_or_default() {
            items.extend(exporter.item(record, &key)?.map(Value::Object));
        }
        // An empty list would answer for the kind, and there is nothing to say about it...
        if !items.is_empty() {
            document.insert(kind.list().to_owned(), Value::Array(items));
        }
    }

    Ok(Export {
        document: Value::Object(document),
        notes: exporter.notes,
    })
}

/// The keys of what is over or waits to be deleted. Nothing is told of those, and nothing else can have their keys.
async fn hidden_keys() -> laravel::Result<Vec<String>> {
    db::query!(
        "SELECT key FROM maintenance_windows WHERE key IS NOT NULL
        UNION SELECT key FROM monitors WHERE key IS NOT NULL AND deleting"
    )
    .select_as()
    .await
}

struct Exporter<'a> {
    snapshot: &'a Snapshot,
    /// What each record is called in the document, which some only are from now on.
    keys: HashMap<Uuid, String>,
    exported: HashMap<Kind, Vec<(&'a Record, String)>>,
    selectors: HashMap<Uuid, Described>,
    notes: Vec<Note>,
}

impl<'a> Exporter<'a> {
    fn new(whose: &Whose, kinds: &[Kind], snapshot: &'a Snapshot, hidden_keys: &[String]) -> Self {
        let mut exporter = Self {
            snapshot,
            keys: HashMap::new(),
            exported: HashMap::new(),
            selectors: HashMap::new(),
            notes: Vec::new(),
        };

        for kind in Kind::ALL {
            let records = snapshot.records(kind);
            let mut taken: HashSet<String> = records.iter().filter_map(|record| record.key.clone()).collect();
            taken.extend(hidden_keys.iter().cloned());
            let known = records
                .iter()
                .filter_map(|record| Some((record.id, record.key.clone()?)));
            exporter.keys.extend(known);

            let mut own: Vec<&Record> = records
                .iter()
                .filter(|record| kinds.contains(&kind) && whose.has(record) && record.phase != Phase::Over)
                .collect();
            own.sort_by(|a, b| (&a.key, a.name.to_lowercase(), a.id).cmp(&(&b.key, b.name.to_lowercase(), b.id)));

            let mut exported = Vec::with_capacity(own.len());
            for record in own {
                let key = record.key.clone().unwrap_or_else(|| new_key(record, &mut taken));
                // It is no longer in the configuration, and naming it would switch it on again...
                if record.is_off && record.was_pruned {
                    exporter.note(
                        kind,
                        &key,
                        "pruned",
                        "Left out, as it was switched off for being gone from its configuration.",
                    );
                    continue;
                }
                exporter.keys.insert(record.id, key.clone());
                exported.push((record, key));
            }
            exporter.exported.insert(kind, exported);
        }

        exporter
    }

    fn note(&mut self, kind: Kind, key: &str, code: &'static str, message: impl Into<String>) {
        self.notes.push(Note {
            kind,
            key: key.to_owned(),
            code,
            message: message.into(),
        });
    }

    fn item(&mut self, record: &Record, key: &str) -> laravel::Result<Option<Fields>> {
        let id = record.id;
        let snapshot = self.snapshot;
        let mut item = Fields::new();
        item.insert("key".to_owned(), json!(key));
        if record.key.is_none() {
            item.insert("adopt_id".to_owned(), json!(id));
        }
        let name = if record.kind == Kind::MaintenanceWindow {
            "title"
        } else {
            "name"
        };
        item.insert(name.to_owned(), json!(record.name));

        match record.kind {
            Kind::NotificationChannel => {
                if let Some(channel) = snapshot.channels.get(&id) {
                    self.channel(&mut item, key, channel);
                }
            }
            Kind::Monitor => {
                if let Some(stored) = snapshot.monitors.get(&id) {
                    self.monitor(&mut item, key, stored)?;
                }
            }
            Kind::Service => {
                if let Some(stored) = snapshot.services.get(&id) {
                    self.service(&mut item, key, stored);
                }
            }
            Kind::StatusPage => {
                if let Some(stored) = snapshot.pages.get(&id) {
                    self.page(&mut item, key, stored);
                }
            }
            Kind::MaintenanceWindow => {
                let stored = snapshot.windows.get(&id);
                let is_said = stored.is_some_and(|stored| self.window(&mut item, key, stored));

                return Ok(is_said.then_some(item));
            }
        }

        Ok(Some(item))
    }

    /// The key of something this record refers to. Without one the document cannot name it.
    fn refer(&mut self, kind: Kind, key: &str, field: &str, id: Uuid) -> Option<String> {
        let known = self.keys.get(&id).cloned();

        if known.is_none() {
            let message =
                format!("Something in {field} has no key, so it is left out. Give it one, or export it as well.");
            self.note(kind, key, "no_key", message);
        }

        known
    }

    fn channel(&mut self, item: &mut Fields, key: &str, channel: &NotificationChannel) {
        item.insert("kind".to_owned(), json!(channel.kind));

        for part in notification_channels::parts(&channel.config) {
            let is_default = match part.field {
                "url" => channel.kind == ChannelKind::Ntfy && part.shown == notification_channels::NTFY,
                "emergency" => part.shown == false,
                _ => false,
            };

            if part.secret.is_some() {
                self.secret(Kind::NotificationChannel, key, part.field);
            }
            if !part.shown.is_null() && !is_default {
                item.insert(part.field.to_owned(), part.shown);
            }
        }

        if channel.rate_limit() != Some(STANDARD_LIMIT) {
            item.insert("rate_limit".to_owned(), json!(channel.rate_limit()));
        }
        if channel.retry_attempts != STANDARD_ATTEMPTS {
            item.insert("retry_attempts".to_owned(), json!(channel.retry_attempts));
        }
        if let Some(id) = channel.backup_channel_id
            && let Some(backup) = self.refer(Kind::NotificationChannel, key, "backup_channel", id)
        {
            item.insert("backup_channel".to_owned(), json!(backup));
        }
        if !channel.enabled {
            item.insert("enabled".to_owned(), json!(false));
        }
    }

    fn secret(&mut self, kind: Kind, key: &str, field: &str) {
        let message = format!("{field} is a secret that nobody can read back. Left out, the stored one is kept.");

        self.note(kind, key, "secret_left_out", message);
    }

    fn monitor(&mut self, item: &mut Fields, key: &str, stored: &monitor_changes::Stored) -> laravel::Result<()> {
        let monitor = &stored.monitor;
        let known = &self.snapshot.known;
        let is_push = monitor.probe.kind() == ProbeKind::Push;
        let mut say = |field: &str, value: Value| {
            item.insert(field.to_owned(), value);
        };

        say("probe", probe(&monitor.probe)?);
        if monitor.interval_seconds != INTERVAL {
            say("interval_seconds", json!(monitor.interval_seconds));
        }
        if monitor.timeout_seconds != TIMEOUT {
            say("timeout_seconds", json!(monitor.timeout_seconds));
        }
        // The quick retry comes with the default retries, and goes when a document names other ones...
        let has_default_retries = monitor.retries == if is_push { 0 } else { RETRIES };
        let quick_retry = (has_default_retries && !is_push).then_some(RETRY_INTERVAL);
        if !has_default_retries {
            say("retries", json!(monitor.retries));
        }
        if monitor.retry_interval_seconds != quick_retry {
            say("retry_interval_seconds", json!(monitor.retry_interval_seconds));
        }
        let numbers = [
            ("reminder_minutes", monitor.reminder_minutes),
            ("degraded_after_ms", monitor.degraded_after_ms),
            ("certificate_warning_days", monitor.certificate_warning_days),
        ];
        for (field, number) in numbers {
            if number.is_some() {
                say(field, json!(number));
            }
        }
        if monitor.inverted {
            say("inverted", json!(true));
        }
        if let Some(name) = monitor.group_id.and_then(|id| known.label(id)) {
            say("group", json!(name));
        }
        if let Some(name) = monitor.environment_id.and_then(|id| known.label(id)) {
            say("environment", json!(name));
        }
        let mut tags: Vec<&String> = stored.tag_ids.iter().filter_map(|id| known.label(*id)).collect();
        tags.sort();
        if !tags.is_empty() {
            say("tags", json!(tags));
        }
        if monitor.paused {
            say("paused", json!(true));
        }

        if !monitor.alert_all_channels {
            let ids = stored.channel_ids.iter().copied();
            let mut channels: Vec<String> = ids
                .filter_map(|id| self.refer(Kind::Monitor, key, "notification_channels", id))
                .collect();
            channels.sort();
            item.insert("notification_channels".to_owned(), json!(channels));
        }
        for field in monitor_changes::secrets_of(&monitor.probe) {
            self.secret(Kind::Monitor, key, &field);
        }

        Ok(())
    }

    fn service(&mut self, item: &mut Fields, key: &str, stored: &services::Stored) {
        let service = &stored.service;

        if let Some(name) = service.group_id.and_then(|id| self.snapshot.known.label(id)) {
            item.insert("group".to_owned(), json!(name));
        }

        let mut roles = Vec::new();
        for role in &stored.roles {
            let mut members: Vec<(String, bool)> = Vec::new();
            for member in role.members.iter() {
                let monitor = self.refer(Kind::Service, key, "roles", member.monitor_id);

                members.extend(monitor.map(|monitor| (monitor, member.is_primary)));
            }
            members.sort();

            if members.is_empty() {
                let message = format!("The role {} has no monitors to name, so it is left out.", role.name);
                self.note(Kind::Service, key, "incomplete", message);
                continue;
            }

            let mut said = Fields::new();
            said.insert("kind".to_owned(), json!(role.kind));
            if role.name != role.kind.label() {
                said.insert("name".to_owned(), json!(role.name));
            }
            if role.impact != role.kind.default_impact() {
                said.insert("impact".to_owned(), json!(role.impact));
            }
            if role.requirement != role.kind.default_requirement(members.len()) {
                said.insert("requirement".to_owned(), json!(role.requirement));
            }
            if let Some(min_up) = role.min_up {
                let most = i32::try_from(members.len()).unwrap_or(i32::MAX);
                if min_up > most {
                    let message = format!(
                        "The role {} needs {min_up} monitors to be up and names {most}, so {most} is what it says here.",
                        role.name
                    );
                    self.note(Kind::Service, key, "incomplete", message);
                }
                said.insert("min_up".to_owned(), json!(min_up.min(most)));
            }
            if role.external {
                said.insert("external".to_owned(), json!(true));
            }
            let members = members.into_iter().map(|(key, is_primary)| match is_primary {
                true => json!({ "key": key, "primary": true }),
                false => json!({ "key": key }),
            });
            said.insert("monitors".to_owned(), members.collect());
            roles.push(Value::Object(said));
        }
        item.insert("roles".to_owned(), Value::Array(roles));

        let mut needs: Vec<(String, Impact)> = Vec::new();
        for (id, impact) in &stored.needs {
            needs.extend(
                self.refer(Kind::Service, key, "depends_on", *id)
                    .map(|key| (key, *impact)),
            );
        }
        needs.sort_by(|a, b| a.0.cmp(&b.0));
        if !needs.is_empty() {
            let needs = needs.into_iter().map(|(key, impact)| match impact {
                Impact::Critical => json!({ "key": key }),
                impact => json!({ "key": key, "impact": impact }),
            });
            item.insert("depends_on".to_owned(), needs.collect());
        }
        if service.muted_at.is_some() {
            item.insert("muted".to_owned(), json!(true));
        }
    }

    fn page(&mut self, item: &mut Fields, key: &str, stored: &status_pages::Stored) {
        let page = &stored.page;
        let texts = [
            ("slug", Some(&page.slug)),
            ("description", page.description.as_ref()),
            ("custom_domain", page.custom_domain.as_ref()),
            ("logo_url", page.logo_url.as_ref()),
            ("footer_text", page.footer_text.as_ref()),
        ];
        for (field, text) in texts {
            item.extend(text.map(|text| (field.to_owned(), json!(text))));
        }
        if page.theme != PageTheme::default() {
            item.insert("theme".to_owned(), json!(page.theme));
        }
        if page.subscriptions_enabled {
            item.insert("subscriptions_enabled".to_owned(), json!(true));
        }
        if page.outage_mails_enabled {
            item.insert("outage_mails_enabled".to_owned(), json!(true));
        }
        // A new page is offline, so a document that says nothing would put a page that is made again offline...
        item.insert("published".to_owned(), json!(page.published));

        let monitors: Vec<String> = stored
            .monitor_ids
            .iter()
            .filter_map(|id| self.refer(Kind::StatusPage, key, "monitors", *id))
            .collect();
        if !monitors.is_empty() {
            item.insert("monitors".to_owned(), json!(monitors));
        }

        let mut services = Vec::new();
        for placement in &stored.services {
            let Some(service) = self.refer(Kind::StatusPage, key, "services", placement.id) else {
                continue;
            };
            let mut said = Fields::new();
            said.insert("key".to_owned(), json!(service));
            if placement.public_name.is_some() {
                said.insert("public_name".to_owned(), json!(placement.public_name));
            }
            let (roles, is_clear) = self.roles_on(placement);
            if !is_clear {
                let message = format!(
                    "The service {service} has several roles of the same kind and name, and the page does not show the first of them. Give them names of their own."
                );
                self.note(Kind::StatusPage, key, "ambiguous_role", message);
            }
            if !roles.is_empty() {
                said.insert("roles".to_owned(), Value::Array(roles));
            }
            services.push(Value::Object(said));
        }
        if !services.is_empty() {
            item.insert("services".to_owned(), Value::Array(services));
        }
    }

    /// The roles that a page shows of a service, in the order the service has them. Roles go by their kind and name, so of
    /// several that share those a document always means the first.
    fn roles_on(&self, placement: &Placement) -> (Vec<Value>, bool) {
        let mut roles = Vec::new();
        let mut hidden: HashSet<(&'static str, &str)> = HashSet::new();
        let mut is_clear = true;
        let service = self.snapshot.services.get(&placement.id);

        for role in service.iter().flat_map(|stored| &stored.roles) {
            let goes_by: (&'static str, &str) = (RoleKind::label(role.kind), &role.name);
            let Some(shown) = placement.roles.iter().find(|shown| shown.id == role.id) else {
                hidden.insert(goes_by);
                continue;
            };
            is_clear &= !hidden.contains(&goes_by);

            let mut said = Fields::new();
            said.insert("kind".to_owned(), json!(role.kind));
            if role.name != role.kind.label() {
                said.insert("name".to_owned(), json!(role.name));
            }
            if shown.public_name.is_some() {
                said.insert("public_name".to_owned(), json!(shown.public_name));
            }
            roles.push(Value::Object(said));
        }

        (roles, is_clear)
    }

    /// Says whether there is anything to say about the window.
    fn window(&mut self, item: &mut Fields, key: &str, stored: &maintenance::Stored) -> bool {
        const KIND: Kind = Kind::MaintenanceWindow;
        let window = &stored.window;

        if window.description.is_some() {
            item.insert("description".to_owned(), json!(window.description));
        }
        match &window.recurrence {
            Some(recurrence) => {
                let mut said = without_nulls(json!(recurrence));
                if said["timezone"] == "UTC"
                    && let Some(fields) = said.as_object_mut()
                {
                    fields.remove("timezone");
                }
                item.insert("recurrence".to_owned(), said);
            }
            None => {
                item.insert("starts_at".to_owned(), json!(window.starts_at));
                item.insert("ends_at".to_owned(), json!(window.ends_at));
            }
        }
        if window.all_monitors {
            item.insert("all_monitors".to_owned(), json!(true));

            return true;
        }

        let mut monitors: Vec<String> = Vec::new();
        for id in &stored.monitor_ids {
            monitors.extend(self.refer(KIND, key, "monitors", *id));
        }
        monitors.sort();
        let selector = self.selectors.remove(&window.id);

        if monitors.is_empty() && selector.is_none() {
            self.note(
                KIND,
                key,
                "incomplete",
                "It covers no monitors anymore, so it is left out.",
            );

            return false;
        }
        if !monitors.is_empty() {
            item.insert("monitors".to_owned(), json!(monitors));
        }
        if let Some(selector) = selector {
            let selector = self.selector(key, selector);
            item.insert("selector".to_owned(), Value::Object(selector));
        }

        true
    }

    fn selector(&mut self, key: &str, selector: Described) -> Fields {
        let labels = [
            ("tags", selector.tags),
            ("groups", selector.groups),
            ("environments", selector.environments),
        ];
        let mut said = Fields::new();

        for (field, labels) in labels {
            let Some(labels) = labels else {
                continue;
            };
            // Without it the selector would match more, so its name stays and the document is refused...
            for label in labels.iter().filter(|label| label.is_deleted) {
                let message = format!("The selector names \"{}\" in {field}, which was deleted.", label.name);
                self.note(Kind::MaintenanceWindow, key, "incomplete", message);
            }
            let names: Vec<String> = labels.into_iter().map(|label| label.name).collect();
            said.insert(field.to_owned(), json!(names));
        }
        if let Some(services) = selector.services {
            let mut keys = Vec::new();
            for service in services {
                keys.extend(self.refer(Kind::MaintenanceWindow, key, "selector.services", service.id));
            }
            keys.sort();
            said.insert("services".to_owned(), json!(keys));
        }

        said
    }
}

impl Whose {
    pub fn has(&self, record: &Record) -> bool {
        match self {
            Whose::Kept(managed_by) => record.managed_by.as_ref() == Some(managed_by),
            Whose::Unmanaged => record.managed_by.is_none(),
        }
    }
}

/// The parts of a probe that say something, without secrets.
fn probe(probe: &Probe) -> laravel::Result<Value> {
    let said = monitor_changes::parts_of(probe)?;

    Ok(without_nulls(Value::Object(said)))
}

fn without_nulls(value: Value) -> Value {
    match value {
        Value::Object(fields) => {
            let said = fields.into_iter().filter(|(_, value)| !value.is_null());

            Value::Object(said.map(|(name, value)| (name, without_nulls(value))).collect())
        }
        Value::Array(items) => items.into_iter().map(without_nulls).collect(),
        value => value,
    }
}

/// A key made of the name, which nothing else of its kind has.
fn new_key(record: &Record, taken: &mut HashSet<String>) -> String {
    let words = record.name.to_lowercase();
    let words: Vec<&str> = words
        .split(|char: char| !char.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    let mut key = words.join("-");
    key.truncate(100);
    if key.is_empty() {
        key = record.kind.name().replace('_', "-");
    }
    let key = key.trim_end_matches('-');
    let numbered = (2..).map(|number| format!("{key}-{number}"));
    let free = [key.to_owned()]
        .into_iter()
        .chain(numbered)
        .find(|key| !taken.contains(key));
    let key = free.unwrap_or_else(|| record.id.to_string());
    debug_assert!(identity::is_key(&key));
    taken.insert(key.clone());

    key
}
