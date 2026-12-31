//! What sets a stored monitor apart from the settings someone sends for it. The forms, the API and a configuration that
//! is applied all ask here, so none of them can call something a change that another does not.

use std::collections::{BTreeSet, HashMap, HashSet};

use laravel::str::Uuid;
use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::actions::monitors::MonitorSettings;
use crate::actions::names::Directory;
use crate::actions::tags::TagChoice;
use crate::models::{
    HttpAuth, HttpHeader, HttpProbe, Monitor, MonitorEnvironment, MonitorGroup, NotificationChannel, Probe, PushProbe,
    Tag, TagColor,
};

/// A field that differs. Of a secret it says no more than that.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Change {
    pub field: String,
    #[serde(flatten)]
    pub what: Difference,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(untagged)]
pub enum Difference {
    Shown { from: Value, to: Value },
    Secret { secret: bool },
}

impl Change {
    pub fn new(field: impl Into<String>, from: impl Serialize, to: impl Serialize) -> Self {
        Self {
            field: field.into(),
            what: Difference::Shown {
                from: json!(from),
                to: json!(to),
            },
        }
    }

    pub fn secret(field: impl Into<String>) -> Self {
        Self {
            field: field.into(),
            what: Difference::Secret { secret: true },
        }
    }

    pub fn is_secret(&self) -> bool {
        matches!(self.what, Difference::Secret { .. })
    }
}

/// A stored monitor with what hangs on it.
pub struct Stored {
    pub monitor: Monitor,
    pub tag_ids: HashSet<Uuid>,
    pub channel_ids: HashSet<Uuid>,
}

impl Stored {
    /// The monitor with the relations these settings say something about.
    pub async fn load(monitor: Monitor, settings: &MonitorSettings) -> laravel::Result<Self> {
        let tag_ids = match &settings.tags {
            Some(_) => monitor.tags().get().await?.iter().map(|tag| tag.id).collect(),
            None => HashSet::new(),
        };
        let channel_ids = match &settings.notification_channel_ids {
            Some(_) => {
                let channels = monitor.notification_channels().get().await?;

                channels.iter().map(|channel| channel.id).collect()
            }
            None => HashSet::new(),
        };

        Ok(Self {
            monitor,
            tag_ids,
            channel_ids,
        })
    }
}

/// The labels and channels there are, by which settings name them.
pub struct Known {
    pub tags: Directory<Tag>,
    pub groups: Directory<MonitorGroup>,
    pub environments: Directory<MonitorEnvironment>,
    pub channels: HashMap<Uuid, NotificationChannel>,
    names: HashMap<Uuid, String>,
}

impl Known {
    pub fn new(
        tags: Vec<Tag>,
        groups: Vec<MonitorGroup>,
        environments: Vec<MonitorEnvironment>,
        channels: Vec<NotificationChannel>,
    ) -> Self {
        let mut names: HashMap<Uuid, String> = HashMap::new();
        names.extend(tags.iter().map(|tag| (tag.id, tag.name.clone())));
        names.extend(groups.iter().map(|group| (group.id, group.name.clone())));
        names.extend(environments.iter().map(|it| (it.id, it.name.clone())));

        Self {
            tags: Directory::new(tags, |tag| &tag.name),
            groups: Directory::new(groups, |group| &group.name),
            environments: Directory::new(environments, |environment| &environment.name),
            channels: channels.into_iter().map(|channel| (channel.id, channel)).collect(),
            names,
        }
    }

    /// Only what these settings say something about.
    pub async fn load(settings: &MonitorSettings) -> laravel::Result<Self> {
        let tags = match &settings.tags {
            Some(_) => Tag::query().order_by(Tag::id.asc()).get().await?,
            None => Vec::new(),
        };
        let groups = match &settings.group {
            Some(_) => MonitorGroup::query().order_by(MonitorGroup::id.asc()).get().await?,
            None => Vec::new(),
        };
        let environments = match &settings.environment {
            Some(_) => {
                let environments = MonitorEnvironment::query();

                environments.order_by(MonitorEnvironment::id.asc()).get().await?
            }
            None => Vec::new(),
        };
        let channels = match &settings.notification_channel_ids {
            Some(ids) => NotificationChannel::find_many(ids.iter().copied()).await?,
            None => Vec::new(),
        };

        Ok(Self::new(tags, groups, environments, channels))
    }

    fn name(&self, id: Uuid) -> String {
        self.names.get(&id).cloned().unwrap_or_else(|| id.to_string())
    }

    /// What a configuration calls the channel.
    pub fn channel(&self, id: Uuid) -> String {
        self.channels
            .get(&id)
            .and_then(|channel| channel.key.clone())
            .unwrap_or_else(|| id.to_string())
    }
}

/// The fields in which the monitor differs from the settings. Whether it is paused is not among them, as that is an event
/// of its own.
pub fn compare(stored: &Stored, settings: &MonitorSettings, known: &Known) -> laravel::Result<Vec<Change>> {
    let monitor = &stored.monitor;
    let mut changes = Vec::new();

    macro_rules! compare_fields {
        ($($field:ident),+ $(,)?) => {
            $(if monitor.$field != settings.$field {
                changes.push(Change::new(stringify!($field), &monitor.$field, &settings.$field));
            })+
        };
    }
    compare_fields!(
        name,
        interval_seconds,
        timeout_seconds,
        retries,
        retry_interval_seconds,
        reminder_minutes,
        degraded_after_ms,
        certificate_warning_days,
        inverted,
    );

    changes.extend(settings.group.as_ref().and_then(|name| {
        let known_id = |name: &str| known.groups.find(name).map(|group| group.id);

        label_change("group", monitor.group_id, name.as_deref(), known_id, known)
    }));
    changes.extend(settings.environment.as_ref().and_then(|name| {
        let known_id = |name: &str| known.environments.find(name).map(|environment| environment.id);

        label_change("environment", monitor.environment_id, name.as_deref(), known_id, known)
    }));

    if let Some(all) = settings
        .alert_all_channels
        .filter(|all| *all != monitor.alert_all_channels)
    {
        changes.push(Change::new("alert_all_channels", monitor.alert_all_channels, all));
    }

    let key = settings.identity.key_or(monitor.key.as_ref());
    if key != monitor.key {
        changes.push(Change::new("key", &monitor.key, key));
    }

    let managed_by = settings.identity.managed_by_or(monitor.managed_by.as_ref());
    if managed_by != monitor.managed_by {
        changes.push(Change::new("managed_by", &monitor.managed_by, managed_by));
    }

    changes.extend(compare_probes(&monitor.probe, &settings.probe)?);
    changes.extend(settings.tags.as_ref().and_then(|tags| tags_change(stored, tags, known)));
    changes.extend(settings.notification_channel_ids.as_ref().and_then(|ids| {
        let ids: HashSet<Uuid> = ids
            .iter()
            .copied()
            .filter(|id| known.channels.contains_key(id))
            .collect();
        let names = |ids: &HashSet<Uuid>| ids.iter().map(|id| known.channel(*id)).collect::<BTreeSet<String>>();

        (ids != stored.channel_ids)
            .then(|| Change::new("notification_channels", names(&stored.channel_ids), names(&ids)))
    }));

    Ok(changes)
}

fn label_change(
    field: &str,
    stored: Option<Uuid>,
    name: Option<&str>,
    known_id: impl Fn(&str) -> Option<Uuid>,
    known: &Known,
) -> Option<Change> {
    let name = name.map(str::trim).filter(|name| !name.is_empty());
    let id = name.and_then(&known_id);
    // A name that nothing goes by yet is of a label still to be made, so the monitor cannot have it...
    let is_same = id == stored && id.is_some() == name.is_some();
    let to = id.map(|id| known.name(id)).or_else(|| name.map(str::to_owned));

    (!is_same).then(|| Change::new(field, stored.map(|id| known.name(id)), to))
}

fn tags_change(stored: &Stored, choices: &[TagChoice], known: &Known) -> Option<Change> {
    let mut chosen: HashMap<Uuid, (&Tag, Option<TagColor>)> = HashMap::new();
    let mut new: BTreeSet<String> = BTreeSet::new();

    for choice in choices.iter().filter(|choice| !choice.name.trim().is_empty()) {
        match known.tags.find(&choice.name) {
            Some(tag) => {
                let (_, color) = chosen.entry(tag.id).or_insert((tag, None));
                *color = choice.color.or(*color);
            }
            None => {
                new.insert(choice.name.trim().to_owned());
            }
        }
    }

    let recolors = chosen
        .values()
        .any(|(tag, color)| color.is_some_and(|color| color != tag.color));
    let is_same = new.is_empty() && chosen.len() == stored.tag_ids.len() && {
        let mut ids = chosen.keys();

        ids.all(|id| stored.tag_ids.contains(id))
    };

    (recolors || !is_same).then(|| {
        let from: BTreeSet<String> = stored.tag_ids.iter().map(|id| known.name(*id)).collect();
        let to: BTreeSet<String> = chosen.values().map(|(tag, _)| tag.name.clone()).chain(new).collect();

        Change::new("tags", from, to)
    })
}

/// The parts in which two probes differ, with a name such as `probe.url`. One of another type has all its parts anew.
pub fn compare_probes(before: &Probe, after: &Probe) -> laravel::Result<Vec<Change>> {
    if before == after {
        return Ok(Vec::new());
    }

    let (from, to) = (shown(before)?, shown(after)?);
    let is_same_type = from["type"] == to["type"];
    let mut changes = Vec::new();

    if !is_same_type {
        changes.push(Change::new("probe.type", &from["type"], &to["type"]));
    }

    let known = if is_same_type { from } else { Map::new() };
    let names: BTreeSet<&String> = known.keys().chain(to.keys()).filter(|name| *name != "type").collect();

    for name in names {
        let (from, to) = (known.get(name), to.get(name));

        match (from, to) {
            (Some(Value::Object(from)), Some(Value::Object(to))) if name == "auth" && from["type"] == to["type"] => {
                if from.get("username") != to.get("username") {
                    let username = |auth: &Map<String, Value>| auth.get("username").cloned();
                    changes.push(Change::new("probe.auth.username", username(from), username(to)));
                }
            }
            _ if from.unwrap_or(&Value::Null) != to.unwrap_or(&Value::Null) => {
                changes.push(Change::new(format!("probe.{name}"), from, to));
            }
            _ => {}
        }
    }

    changes.extend(changed_secrets(before, after).into_iter().map(Change::secret));

    Ok(changes)
}

/// The parts of a probe that a new monitor does not have by itself.
pub fn describe_probe(probe: &Probe) -> laravel::Result<Vec<Change>> {
    let defaults = match probe {
        Probe::Http(_) => shown(&Probe::Http(HttpProbe::default()))?,
        _ => Map::new(),
    };
    let secrets = changed_secrets(&Probe::Push(PushProbe::default()), probe);

    Ok(shown(probe)?
        .into_iter()
        .filter(|(name, value)| name == "type" || (!value.is_null() && defaults.get(name) != Some(value)))
        .map(|(name, value)| Change::new(format!("probe.{name}"), Value::Null, value))
        .chain(secrets.into_iter().map(Change::secret))
        .collect())
}

fn shown(probe: &Probe) -> laravel::Result<Map<String, Value>> {
    match serde_json::to_value(probe.without_secrets())? {
        Value::Object(parts) => Ok(parts),
        _ => Ok(Map::new()),
    }
}

/// The secrets of `after` that `before` does not have in the same place.
fn changed_secrets(before: &Probe, after: &Probe) -> Vec<String> {
    let Probe::Http(after) = after else {
        return Vec::new();
    };
    let before = match before {
        Probe::Http(before) => Some(before),
        _ => None,
    };
    let known = before.map(|before| before.headers.as_slice()).unwrap_or_default();
    let is_new = |index: usize| {
        let value = &after.headers[index].value;

        value.is_some() && HttpHeader::counterpart(known, &after.headers, index).is_none_or(|it| it.value != *value)
    };

    let mut fields: Vec<String> = (0..after.headers.len())
        .filter(|index| is_new(*index))
        .map(|index| format!("probe.headers[{index}].value"))
        .collect();

    match (before.and_then(|before| before.auth.as_ref()), &after.auth) {
        (Some(HttpAuth::Basic { password: known, .. }), Some(HttpAuth::Basic { password, .. })) => {
            if known != password {
                fields.push("probe.auth.password".to_owned());
            }
        }
        (Some(HttpAuth::Bearer { token: known }), Some(HttpAuth::Bearer { token })) => {
            if known != token {
                fields.push("probe.auth.token".to_owned());
            }
        }
        (_, Some(HttpAuth::Basic { password: Some(_), .. })) => fields.push("probe.auth.password".to_owned()),
        (_, Some(HttpAuth::Bearer { token: Some(_) })) => fields.push("probe.auth.token".to_owned()),
        _ => {}
    }

    fields
}

/// The names of the fields for the log: a probe by its parts, and one of another type by that alone.
pub fn logged(changes: &[Change]) -> Vec<String> {
    let has_other_type = changes.iter().any(|change| change.field == "probe.type");
    let mut names: Vec<String> = Vec::new();

    for change in changes {
        let name = match change.field.strip_prefix("probe.") {
            Some(part) if has_other_type && part != "type" => continue,
            Some(part) => part.split(['.', '[']).next().unwrap_or(part),
            None => &change.field,
        };

        if !names.iter().any(|known| known == name) {
            names.push(name.to_owned());
        }
    }

    names
}
