use std::collections::BTreeSet;

use laravel::db;
use laravel::model::{BelongsToMany, Faker, IntoCreate, create, factory, model};
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::tz::TimeZone;
use laravel::time::{SignedDuration, Timestamp, Weekday, civil};
use serde::{Deserialize, Serialize};

use crate::models::{ManagedBy, Monitor};

/// Planned work during which the covered monitors are not checked and show as under maintenance.
#[model]
pub struct MaintenanceWindow {
    pub id: Uuid,
    pub title: String,
    /// Shown to visitors of every status page that lists a covered monitor.
    pub description: Option<String>,
    /// When the window starts, or a repeating window's first occurrence.
    pub starts_at: Timestamp,
    /// When the window ends, or a repeating window's first occurrence.
    pub ends_at: Timestamp,
    /// How the window repeats after its first occurrence; `None` for one-off work.
    pub recurrence: Option<Recurrence>,
    /// Covers every monitor, including ones added after the window was planned.
    #[default]
    pub all_monitors: bool,
    /// Covers whatever it matches at the moment, beside the monitors chosen one by one.
    #[serde(skip)]
    pub selector: Option<Selector>,
    /// When someone said the work was done while a repeating window was in progress; that occurrence ended then.
    /// One-off work that is finished early simply gets an earlier end.
    pub finished_at: Option<Timestamp>,
    /// When one-off work that was finished early should have ended.
    #[serde(skip)]
    pub planned_ends_at: Option<Timestamp>,
    /// What scripts and tools find this record by, unique among its kind; `None` for one made by hand.
    #[serde(skip)]
    pub key: Option<String>,
    #[serde(skip)]
    pub managed_by: Option<ManagedBy>,
    /// The API key that made it, which decides whether a key that may only do maintenance can touch it.
    #[serde(skip)]
    pub api_key_id: Option<Uuid>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,

    /// The monitors chosen one by one. What the window covers is up to `actions::coverage`.
    #[belongs_to_many]
    pub monitors: BelongsToMany<Monitor>,
}

/// Picks monitors by what they are labelled with. A monitor has to match every field that is set, and matches a field
/// with any of its labels. A label that was deleted stays in it and matches nothing.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, db::Json)]
pub struct Selector {
    pub tags: Option<Vec<Label>>,
    pub groups: Option<Vec<Label>>,
    pub environments: Option<Vec<Label>>,
    pub services: Option<Vec<Label>>,
}

/// A tag, group, environment or service, with the name it had when it was chosen.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Label {
    pub id: Uuid,
    pub name: String,
}

impl Selector {
    /// The tags, groups, environments and services it goes by, in that order.
    pub fn fields(&self) -> [&Option<Vec<Label>>; 4] {
        [&self.tags, &self.groups, &self.environments, &self.services]
    }

    /// Whether it says nothing, which matches nothing.
    pub fn is_blank(&self) -> bool {
        self.fields().iter().all(|field| field.is_none())
    }

    /// Whether it picks by the same labels, whatever they were called at the time.
    pub fn picks_like(&self, other: &Selector) -> bool {
        let ids = |field: &Option<Vec<Label>>| {
            field
                .as_ref()
                .map(|labels| labels.iter().map(|label| label.id).collect::<BTreeSet<Uuid>>())
        };

        self.fields().map(ids) == other.fields().map(ids)
    }
}

/// One stretch of time during which a window is in effect.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Occurrence {
    pub starts_at: Timestamp,
    pub ends_at: Timestamp,
}

impl Occurrence {
    pub fn is_in_progress(&self) -> bool {
        let now = laravel::now().timestamp();

        self.starts_at <= now && self.ends_at > now
    }
}

/// A window that comes back, defined by its local wall-clock start so it keeps its time of day across DST changes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, db::Json)]
pub struct Recurrence {
    #[serde(flatten)]
    pub frequency: Frequency,
    #[serde(with = "wall_clock")]
    pub start_time: civil::Time,
    pub duration_minutes: i32,
    /// The IANA time zone `start_time` and `until` are read in.
    pub timezone: String,
    /// The last local date an occurrence may start on.
    pub until: Option<civil::Date>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "frequency", rename_all = "snake_case")]
pub enum Frequency {
    Daily,
    Weekly {
        weekdays: Vec<DayOfWeek>,
    },
    /// In months without that day, the window falls on the month's last day.
    Monthly {
        day_of_month: i8,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum FrequencyKind {
    Daily,
    Weekly,
    Monthly,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum DayOfWeek {
    Monday,
    Tuesday,
    Wednesday,
    Thursday,
    Friday,
    Saturday,
    Sunday,
}

impl MaintenanceWindow {
    /// The occurrence in progress at `at`, or else the next one to start; `None` once the window is over for good.
    pub fn next_occurrence(&self, at: Timestamp) -> Option<Occurrence> {
        match &self.recurrence {
            None => (self.ends_at > at).then_some(self.first_occurrence()),
            Some(recurrence) => {
                let next = recurrence.next_after(at.max(self.starts_at))?;

                match self.finished_early(next) {
                    true => recurrence.next_after(next.ends_at),
                    false => Some(next),
                }
            }
        }
    }

    /// When the latest occurrence that was over by `at` ended.
    pub fn last_ended(&self, at: Timestamp) -> Option<Timestamp> {
        let last = match &self.recurrence {
            None => self.first_occurrence(),
            Some(recurrence) => match self.finished_occurrence().filter(|finished| finished.ends_at > at) {
                // The occurrence someone finished would still be running; it ended when they said so.
                Some(finished) => return Some(finished.ends_at.min(self.finished_at?)),
                None => recurrence.last_before(at)?,
            },
        };
        let ended_at = match self.finished_early(last) {
            true => self.finished_at?,
            false => last.ends_at,
        };

        (last.starts_at >= self.starts_at && ended_at <= at).then_some(ended_at)
    }

    /// The occurrence of a repeating window that was in progress when someone finished it.
    fn finished_occurrence(&self) -> Option<Occurrence> {
        let finished_at = self.finished_at?;

        self.recurrence
            .as_ref()?
            .next_after(finished_at)
            .filter(|occurrence| occurrence.starts_at <= finished_at)
    }

    fn finished_early(&self, occurrence: Occurrence) -> bool {
        self.finished_at
            .is_some_and(|finished_at| occurrence.starts_at <= finished_at && finished_at < occurrence.ends_at)
    }

    pub fn is_active_at(&self, at: Timestamp) -> bool {
        self.next_occurrence(at)
            .is_some_and(|occurrence| occurrence.starts_at <= at)
    }

    pub fn is_active(&self) -> bool {
        self.is_active_at(laravel::now().timestamp())
    }

    pub fn is_past(&self) -> bool {
        self.next_occurrence(laravel::now().timestamp()).is_none()
    }

    fn first_occurrence(&self) -> Occurrence {
        Occurrence {
            starts_at: self.starts_at,
            ends_at: self.ends_at,
        }
    }
}

// Occurrences last at most a day, so one that started the day before yesterday is over, and monthly ones are at most 31 days apart...
const DAYS_BEHIND: i64 = 2;
const DAYS_AHEAD: i64 = 62;

impl Recurrence {
    pub const MAX_DURATION_MINUTES: i32 = 24 * 60;

    /// Whether it says the same. Weekdays have no order.
    pub fn repeats_like(&self, other: &Recurrence) -> bool {
        let sorted = |recurrence: &Recurrence| {
            let mut sorted = recurrence.clone();
            if let Frequency::Weekly { weekdays } = &mut sorted.frequency {
                weekdays.sort_by_key(|day| day.weekday().to_monday_zero_offset());
                weekdays.dedup();
            }

            sorted
        };

        sorted(self) == sorted(other)
    }

    /// The occurrence in progress at `at`, or else the next one to start; `None` once the series has ended.
    pub fn next_after(&self, at: Timestamp) -> Option<Occurrence> {
        let today = self.zone().to_datetime(at).date();

        (-DAYS_BEHIND..=DAYS_AHEAD)
            .filter_map(|offset| self.occurrence_on(today.checked_add(offset.days()).ok()?))
            .find(|occurrence| occurrence.ends_at > at)
    }

    /// The latest occurrence that was over by `at`.
    pub fn last_before(&self, at: Timestamp) -> Option<Occurrence> {
        let today = self.zone().to_datetime(at).date();

        (-DAYS_AHEAD..=1)
            .rev()
            .filter_map(|offset| self.occurrence_on(today.checked_add(offset.days()).ok()?))
            .find(|occurrence| occurrence.ends_at <= at)
    }

    /// The occurrence that starts on the local `date`, if the series has one that day.
    pub fn occurrence_on(&self, date: civil::Date) -> Option<Occurrence> {
        if self.until.is_some_and(|until| date > until) {
            return None;
        }

        let repeats = match &self.frequency {
            Frequency::Daily => true,
            Frequency::Weekly { weekdays } => weekdays.iter().any(|day| day.weekday() == date.weekday()),
            Frequency::Monthly { day_of_month } => date.day() == (*day_of_month).min(date.days_in_month()),
        };

        if !repeats {
            return None;
        }

        // A start time skipped by a DST change moves forward with the clocks, and a repeated one takes its first instance...
        let starts_at = self.zone().to_timestamp(date.to_datetime(self.start_time)).ok()?;
        let ends_at = starts_at
            .checked_add(SignedDuration::from_mins(self.duration_minutes.into()))
            .ok()?;

        Some(Occurrence { starts_at, ends_at })
    }

    fn zone(&self) -> TimeZone {
        TimeZone::get(&self.timezone).unwrap_or(TimeZone::UTC)
    }
}

impl DayOfWeek {
    pub fn weekday(self) -> Weekday {
        match self {
            DayOfWeek::Monday => Weekday::Monday,
            DayOfWeek::Tuesday => Weekday::Tuesday,
            DayOfWeek::Wednesday => Weekday::Wednesday,
            DayOfWeek::Thursday => Weekday::Thursday,
            DayOfWeek::Friday => Weekday::Friday,
            DayOfWeek::Saturday => Weekday::Saturday,
            DayOfWeek::Sunday => Weekday::Sunday,
        }
    }
}

/// A time of day as `HH:MM`, the way people write a window's start.
mod wall_clock {
    use laravel::time::civil::Time;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(time: &Time, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(&time.strftime("%H:%M"))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Time, D::Error> {
        String::deserialize(deserializer)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}

#[factory(MaintenanceWindow)]
pub struct MaintenanceWindowFactory;

impl MaintenanceWindowFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<MaintenanceWindow> {
        create!(MaintenanceWindow {
            title: fake.name(),
            starts_at: laravel::now().minus(10.minutes()),
            ends_at: laravel::now().plus(1.hour()),
        })
    }

    pub fn covering_all(self) -> Self {
        self.state(|window, _| window.all_monitors(true))
    }

    /// Repeats from its first occurrence after the current time.
    pub fn repeating(self, recurrence: Recurrence) -> Self {
        self.state(move |window, _| {
            let first = recurrence
                .next_after(laravel::now().timestamp())
                .expect("the recurrence has an occurrence ahead");

            window
                .starts_at(first.starts_at)
                .ends_at(first.ends_at)
                .recurrence(Some(recurrence.clone()))
        })
    }
}
