use std::collections::HashMap;

use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::validation::invalid;

use crate::actions::services;
use crate::automations::catalog::NodeKind;
use crate::automations::events;
use crate::automations::graph::Scope;
use crate::automations::subject::Subject;
use crate::automations::{flows, runtime};
use crate::http::handlers::automations::{TEST_RUN, ensure_in_use};
use crate::models::{Flow, Monitor, Service, ServiceRole, ServiceRoleMember, Tag, User};

#[laravel::input]
#[validate(authenticated)]
pub struct TestRun {
    /// A recent event to try the draft on; without one, an event is made up.
    event_id: Option<Uuid>,
    /// The trigger the event starts, such as `trigger.monitor_down`.
    event_type: NodeKind,
    /// Which handle to leave by at nodes that would wait or decide, by node id.
    #[serde(default)]
    decisions: HashMap<String, String>,
}

/// Walks the draft for an event without sending or waiting, and hands the editor the trace.
pub async fn store(
    Authenticated(user): Authenticated<User>,
    flow: Flow,
    Valid(form): Valid<TestRun>,
) -> laravel::Result<Redirect> {
    ensure_in_use(&flow)?;

    let draft = flows::draft(&flow, Some(user.id)).await?;
    let Some((_, trigger, scope)) = draft.graph.trigger() else {
        invalid!(event_type => "Give this automation one trigger before testing it.");
    };
    let Some(event_type) = trigger.event().filter(|_| trigger == form.event_type) else {
        invalid!(event_type => "This event does not start the automation's trigger.");
    };

    let event = match form.event_id {
        Some(id) => {
            let Some(event) = events::find(id).await?.filter(|event| event.kind == event_type.name()) else {
                invalid!(event_id => "This event can no longer be used. Pick another one.");
            };

            event
        }
        None => {
            let subject = if event_type.is_about_service() {
                let Some(service) = service_in(&scope).await? else {
                    invalid!(event_id => "Add a service first, so there is something to test with.");
                };

                Subject::Service(Box::new(service))
            } else {
                let Some(monitor) = monitor_in(&scope).await? else {
                    invalid!(event_id => "Add a monitor first, so there is something to test with.");
                };

                Subject::Monitor(Box::new(monitor))
            };

            events::sample(event_type, &subject).await?
        }
    };

    let run = runtime::test(&flow, &draft, &event, &form.decisions).await?;

    Ok(Redirect::back().with(TEST_RUN, run.id))
}

/// A monitor the trigger listens to, or any monitor when it listens to none that exists.
async fn monitor_in(scope: &Scope) -> laravel::Result<Option<Monitor>> {
    let ids = scope.ids().to_vec();
    let oldest = || {
        Monitor::query()
            .order_by(Monitor::created_at.asc())
            .order_by(Monitor::id.asc())
    };

    let scoped = match scope {
        Scope::All => None,
        Scope::Monitor { .. } => oldest().filter(Monitor::id.is_in(ids)).first().await?,
        Scope::Group { .. } => oldest().filter(Monitor::group_id.is_in(ids)).first().await?,
        Scope::Environment { .. } => oldest().filter(Monitor::environment_id.is_in(ids)).first().await?,
        Scope::Tag { .. } => match Tag::query().filter(Tag::id.is_in(ids)).first().await? {
            Some(tag) => tag.monitors().query().first().await?,
            None => None,
        },
        Scope::Service { .. } => {
            let role_ids = ServiceRole::query()
                .filter(ServiceRole::service_id.is_in(ids))
                .pluck(ServiceRole::id)
                .await?;
            let monitor_ids = ServiceRoleMember::query()
                .filter(ServiceRoleMember::service_role_id.is_in(role_ids))
                .pluck(ServiceRoleMember::monitor_id)
                .await?;

            oldest().filter(Monitor::id.is_in(monitor_ids)).first().await?
        }
    };

    match scoped {
        Some(monitor) => Ok(Some(monitor)),
        None => oldest().first().await,
    }
}

/// The same for a service.
async fn service_in(scope: &Scope) -> laravel::Result<Option<Service>> {
    let services = services::all().await?;
    let is_in_scope = |service: &Service| match scope {
        Scope::Service { ids } => ids.contains(&service.id),
        Scope::Group { ids } => service.group_id.is_some_and(|id| ids.contains(&id)),
        _ => true,
    };
    let position = services.iter().position(is_in_scope).unwrap_or(0);

    Ok(services.into_iter().nth(position))
}
