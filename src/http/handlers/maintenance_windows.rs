use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::{Timestamp, civil};
use laravel::validation::{Sometimes, invalid};
use serde_json::{Value, json};

use crate::actions::coverage::{self, Choices, Coverage, Described, Selection};
use crate::actions::identity::{Identity, Key};
use crate::actions::logs::{self, Event};
use crate::actions::maintenance::{self as maintenance_actions, Author, MaintenanceSettings, Schedule, Start};
use crate::http::handlers::status_pages::monitor_options;
use crate::http::toast;
use crate::models::{
    DayOfWeek, Frequency, FrequencyKind, MaintenanceWindow, ManagedBy, MonitorEnvironment, MonitorGroup, Recurrence,
    Service, Tag,
};

/// A window as a person or API client describes it: a start and an end, a recurrence, or a duration to start now.
#[laravel::input]
#[validate(authenticated)]
pub struct MaintenanceWindowForm {
    #[validate(required, max_length(255))]
    title: String,
    #[validate(max_length(2000))]
    description: Option<String>,
    #[validate(required_without_all(recurrence, duration_minutes), label = "start time")]
    starts_at: Option<Timestamp>,
    #[validate(
        required_without_all(recurrence, duration_minutes),
        after(starts_at),
        label = "end time"
    )]
    ends_at: Option<Timestamp>,
    recurrence: Option<RecurrenceForm>,
    /// Starts the work now, by the clock of the server. A script that hangs or is forgotten keeps its monitors quiet for
    /// a day at most; longer work is planned, with an end someone thought about.
    #[validate(between(1, 1440), label = "duration")]
    duration_minutes: Option<i32>,
    #[serde(default)]
    pub all_monitors: bool,
    #[serde(default)]
    pub monitor_ids: Vec<Uuid>,
    /// Monitors by the keys scripts gave them, which come on top of `monitor_ids`.
    #[serde(default)]
    monitor_keys: Vec<String>,
    /// A field nobody knows is refused: a selector that leaves out what was meant covers too much.
    #[validate(allowed_keys("tags", "groups", "environments", "services"))]
    selector: Option<Choices>,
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
    // Of a window that is over nobody knows what its selector matched back then, so no number is shown.
    let live: Vec<MaintenanceWindow> = windows.iter().filter(|window| !window.is_past()).cloned().collect();
    let covered = coverage::of(&live, None).await?;
    let selectors = coverage::describe(&windows).await?;

    let windows: Vec<Value> = windows
        .iter()
        .map(|window| summarize(window, selectors.get(&window.id), covered.get(&window.id)))
        .collect();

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
            "selector": selector_of(earlier).await?,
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
            "selector": null,
        }),
    };

    Ok(inertia::render(
        "maintenance/Create",
        props! {
            window,
            monitors => monitor_options().await?,
            labels => label_options().await?,
        },
    ))
}

pub async fn store(Valid(form): Valid<MaintenanceWindowForm>) -> laravel::Result<Redirect> {
    let window = maintenance_actions::create(form.plan(Author::default()).await?).await?;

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
                "selector": selector_of(&maintenance_window).await?,
            }),
            monitors => monitor_options().await?,
            labels => label_options().await?,
        },
    ))
}

pub async fn update(
    maintenance_window: MaintenanceWindow,
    Valid(form): Valid<MaintenanceWindowForm>,
) -> laravel::Result<Redirect> {
    let saved = maintenance_actions::update(maintenance_window, form.plan(Author::default()).await?).await?;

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

/// What a selector can go by. Services go by their id, as they have no name that is unique regardless of case.
async fn label_options() -> laravel::Result<Value> {
    let tags = Tag::query().order_by(Tag::name.asc()).get().await?;
    let groups = MonitorGroup::query().order_by(MonitorGroup::name.asc()).get().await?;
    let environments = MonitorEnvironment::query()
        .order_by(MonitorEnvironment::name.asc())
        .get()
        .await?;
    let services = Service::query().order_by(Service::name.asc()).get().await?;

    Ok(json!({
        "tags": tags.iter().map(|tag| json!({ "id": tag.name, "name": tag.name, "color": tag.color })).collect::<Vec<_>>(),
        "groups": groups.iter().map(|group| json!({ "id": group.name, "name": group.name })).collect::<Vec<_>>(),
        "environments": environments
            .iter()
            .map(|environment| json!({ "id": environment.name, "name": environment.name }))
            .collect::<Vec<_>>(),
        "services": services
            .iter()
            .map(|service| json!({ "id": service.id, "name": service.name }))
            .collect::<Vec<_>>(),
    }))
}

async fn selector_of(window: &MaintenanceWindow) -> laravel::Result<Option<Described>> {
    Ok(coverage::describe(std::slice::from_ref(window))
        .await?
        .remove(&window.id))
}

/// What a request says is covered, once everything it names is known to exist.
pub async fn selection(
    all_monitors: bool,
    mut monitor_ids: Vec<Uuid>,
    monitor_keys: &[String],
    selector: Option<&Choices>,
) -> laravel::Result<Selection> {
    let selector = match selector {
        Some(choices) => coverage::resolve(choices).await?,
        None => None,
    };

    if all_monitors && selector.is_some() {
        invalid!(selector => "Cover all monitors or use a selector, not both.");
    }

    monitor_ids.extend(coverage::monitors_with(monitor_keys).await?);

    Ok(Selection {
        all_monitors,
        monitor_ids,
        selector,
    })
}

impl MaintenanceWindowForm {
    /// Whether it asks for work to start now instead of planning it.
    pub fn starts_now(&self) -> bool {
        self.duration_minutes.is_some()
    }

    async fn covers(&self) -> laravel::Result<Selection> {
        let ids = self.monitor_ids.clone();

        selection(self.all_monitors, ids, &self.monitor_keys, self.selector.as_ref()).await
    }

    pub async fn start(self, author: Author) -> laravel::Result<Start> {
        if self.starts_at.is_some() || self.ends_at.is_some() || self.recurrence.is_some() {
            invalid!(duration_minutes => "Work with a duration starts now, so leave out the start, the end and the recurrence.");
        }

        Ok(Start {
            covers: self.covers().await?,
            identity: Identity::new(&self.key, &self.managed_by),
            title: self.title,
            description: self.description,
            minutes: self.duration_minutes.unwrap_or_default(),
            author,
        })
    }

    pub async fn plan(self, author: Author) -> laravel::Result<MaintenanceSettings> {
        if self.starts_now() {
            invalid!(duration_minutes => "Only a new window or one named by its key can be started with a duration.");
        }

        let covers = self.covers().await?;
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
            covers,
            identity,
            author,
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

fn summarize(window: &MaintenanceWindow, selector: Option<&Described>, coverage: Option<&Coverage>) -> Value {
    let now = laravel::now().timestamp();
    let next = window.next_occurrence(now);
    let state = match next {
        Some(next) if next.starts_at <= now => "active",
        Some(_) => "upcoming",
        None => "past",
    };
    let covered = match coverage {
        Some(Coverage::Only(ids)) => Some(ids.len()),
        _ => None,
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
        "selector": selector,
        "covered": covered,
        "state": state,
    })
}
