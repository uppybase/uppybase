use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::{Timestamp, civil};
use laravel::validation::{Sometimes, invalid};
use serde_json::{Value, json};

use crate::actions::identity::{Identity, Key};
use crate::actions::logs::{self, Event};
use crate::actions::maintenance::{self as maintenance_actions, MaintenanceSettings, Schedule};
use crate::http::handlers::status_pages::monitor_options;
use crate::http::toast;
use crate::models::{DayOfWeek, Frequency, FrequencyKind, MaintenanceWindow, ManagedBy, Recurrence};

/// A window as a person or API client describes it: a start and an end, or a recurrence.
#[laravel::input]
#[validate(authenticated)]
pub struct MaintenanceWindowForm {
    #[validate(required, max_length(255))]
    title: String,
    #[validate(max_length(2000))]
    description: Option<String>,
    #[validate(required_without(recurrence), label = "start time")]
    starts_at: Option<Timestamp>,
    #[validate(required_without(recurrence), after(starts_at), label = "end time")]
    ends_at: Option<Timestamp>,
    recurrence: Option<RecurrenceForm>,
    #[serde(default)]
    all_monitors: bool,
    #[serde(default)]
    monitor_ids: Vec<Uuid>,
    /// What scripts and tools find it by. Omitted keeps it, `null` clears it.
    #[validate(Key)]
    key: Sometimes<Option<String>>,
    managed_by: Sometimes<Option<ManagedBy>>,
}

#[laravel::input]
pub struct RecurrenceForm {
    frequency: FrequencyKind,
    #[serde(default)]
    #[validate(required_if(frequency, "weekly"), max_items(7), distinct)]
    weekdays: Vec<DayOfWeek>,
    #[validate(required_if(frequency, "monthly"), between(1, 31), label = "day of the month")]
    day_of_month: Option<i8>,
    #[validate(
        required,
        regex(r"\A([01][0-9]|2[0-3]):[0-5][0-9]\z").message("Enter the start time as HH:MM, such as 02:30."),
        label = "start time"
    )]
    start_time: String,
    #[validate(required, between(1, 1440), label = "duration")]
    duration_minutes: i32,
    #[validate(timezone)]
    timezone: Option<String>,
    until: Option<civil::Date>,
}

pub async fn index() -> laravel::Result<Page> {
    let windows = MaintenanceWindow::query()
        .with(MaintenanceWindow::monitors)
        .order_by(MaintenanceWindow::starts_at.desc())
        .order_by(MaintenanceWindow::id.desc())
        .get()
        .await?;

    let windows: Vec<Value> = windows.iter().map(summarize).collect();

    Ok(inertia::render("maintenance/Index", props! { windows }))
}

#[laravel::query]
pub struct CreateQuery {
    /// Monitors to cover from the start, as ids separated by commas: a service's, when the window is planned from it.
    monitors: Option<String>,
    /// A window to plan again: its title, description and monitors are filled in, its times are not.
    from: Option<Uuid>,
}

pub async fn create(Query(query): Query<CreateQuery>) -> laravel::Result<Page> {
    let monitor_ids: Vec<Uuid> = query
        .monitors
        .iter()
        .flat_map(|ids| ids.split(','))
        .filter_map(|id| id.trim().parse().ok())
        .collect();
    let earlier = match query.from {
        Some(id) => {
            MaintenanceWindow::query()
                .with(MaintenanceWindow::monitors)
                .find(id)
                .await?
        }
        None => None,
    };
    let window = match &earlier {
        Some(earlier) => json!({
            "title": earlier.title,
            "description": earlier.description,
            "starts_at": null,
            "ends_at": null,
            "recurrence": null,
            "all_monitors": earlier.all_monitors,
            "monitor_ids": earlier.monitors.iter().map(|monitor| monitor.id).collect::<Vec<_>>(),
        }),
        None => json!({
            "title": "",
            "description": "",
            "starts_at": null,
            "ends_at": null,
            "recurrence": null,
            "all_monitors": false,
            "monitor_ids": monitor_ids,
        }),
    };

    Ok(inertia::render(
        "maintenance/Create",
        props! {
            window,
            monitors => monitor_options().await?,
        },
    ))
}

pub async fn store(Valid(form): Valid<MaintenanceWindowForm>) -> laravel::Result<Redirect> {
    let window = maintenance_actions::create(form.settings()?).await?;

    logs::record(Event::MaintenanceCreated).on(&window).await?;
    toast::success("maintenance_created", &window.title)?;

    Ok(redirect!(index))
}

pub async fn edit(maintenance_window: MaintenanceWindow) -> laravel::Result<Page> {
    let monitor_ids: Vec<Uuid> = maintenance_window
        .monitors()
        .get()
        .await?
        .iter()
        .map(|monitor| monitor.id)
        .collect();

    Ok(inertia::render(
        "maintenance/Edit",
        props! {
            window => json!({
                "id": maintenance_window.id,
                "title": maintenance_window.title,
                "description": maintenance_window.description,
                "starts_at": maintenance_window.starts_at,
                "ends_at": maintenance_window.ends_at,
                "recurrence": maintenance_window.recurrence,
                "all_monitors": maintenance_window.all_monitors,
                "monitor_ids": monitor_ids,
            }),
            monitors => monitor_options().await?,
        },
    ))
}

pub async fn update(
    maintenance_window: MaintenanceWindow,
    Valid(form): Valid<MaintenanceWindowForm>,
) -> laravel::Result<Redirect> {
    let saved = maintenance_actions::update(maintenance_window, form.settings()?).await?;

    saved.log(Event::MaintenanceCreated, Event::MaintenanceUpdated).await?;
    let window = saved.into_inner();
    toast::success("maintenance_updated", &window.title)?;

    Ok(redirect!(index))
}

pub async fn destroy(maintenance_window: MaintenanceWindow) -> laravel::Result<Redirect> {
    let entry = logs::record(Event::MaintenanceDeleted).on(&maintenance_window);
    toast::success("maintenance_deleted", &maintenance_window.title)?;
    maintenance_actions::delete(maintenance_window).await?;
    entry.await?;

    Ok(redirect!(index))
}

impl MaintenanceWindowForm {
    pub fn settings(self) -> laravel::Result<MaintenanceSettings> {
        let identity = Identity::new(&self.key, &self.managed_by);
        let schedule = match (self.recurrence, self.starts_at, self.ends_at) {
            (Some(recurrence), _, _) => Schedule::Repeating(recurrence.recurrence()?),
            (None, Some(starts_at), Some(ends_at)) => Schedule::Once { starts_at, ends_at },
            (None, _, _) => invalid!(starts_at => "A window needs a start and an end time, or a recurrence."),
        };

        Ok(MaintenanceSettings {
            title: self.title,
            description: self.description,
            schedule,
            all_monitors: self.all_monitors,
            monitor_ids: self.monitor_ids,
            identity,
        })
    }
}

impl RecurrenceForm {
    fn recurrence(self) -> laravel::Result<Recurrence> {
        let frequency = match self.frequency {
            FrequencyKind::Daily => Frequency::Daily,
            FrequencyKind::Weekly => Frequency::Weekly {
                weekdays: self.weekdays,
            },
            FrequencyKind::Monthly => Frequency::Monthly {
                day_of_month: self.day_of_month.unwrap_or(1),
            },
        };

        Ok(Recurrence {
            frequency,
            start_time: self.start_time.parse()?,
            duration_minutes: self.duration_minutes,
            timezone: self.timezone.unwrap_or_else(|| "UTC".into()),
            until: self.until,
        })
    }
}

fn summarize(window: &MaintenanceWindow) -> Value {
    let now = laravel::now().timestamp();
    let next = window.next_occurrence(now);
    let state = match next {
        Some(next) if next.starts_at <= now => "active",
        Some(_) => "upcoming",
        None => "past",
    };
    let monitors: Vec<&str> = window.monitors.iter().map(|monitor| monitor.name.as_str()).collect();

    json!({
        "id": window.id,
        "title": window.title,
        "description": window.description,
        "starts_at": window.starts_at,
        "ends_at": window.ends_at,
        "recurrence": window.recurrence,
        "next": next,
        "all_monitors": window.all_monitors,
        "monitors": monitors,
        "state": state,
    })
}
