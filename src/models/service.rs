use laravel::model::{BelongsTo, Faker, HasMany, IntoCreate, create, factory, model};
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

use crate::models::{ManagedBy, Monitor, MonitorGroup, ReportedStatus};

/// Monitors that together deliver one thing, such as a webshop. Each plays a role, and the roles decide how the
/// service reads. A monitor sits in at most one service.
#[model]
pub struct Service {
    pub id: Uuid,
    pub name: String,
    pub group_id: Option<Uuid>,
    /// Since when its incidents are recorded, which is where its uptime starts.
    pub measured_since: Timestamp,
    /// Since when nothing is sent about it. Its checks, incidents and uptime go on, as do the alerts of its monitors.
    pub muted_at: Option<Timestamp>,
    /// What a person says about it until they close the incident they reported. The worse of this and what its monitors
    /// say counts.
    #[serde(skip)]
    pub reported_status: Option<ReportedStatus>,
    /// How it stood when that was last recorded. What people see is worked out when it is read.
    #[serde(skip)]
    pub recorded_status: Option<ServiceStatus>,
    /// What scripts and tools find this record by, unique among its kind; `None` for one made by hand.
    #[serde(skip)]
    pub key: Option<String>,
    #[serde(skip)]
    pub managed_by: Option<ManagedBy>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,

    #[has_many]
    pub roles: HasMany<ServiceRole>,
    #[belongs_to]
    pub group: BelongsTo<Option<MonitorGroup>>,
}

/// One part of a service, such as its database, played by one or more monitors.
#[model]
pub struct ServiceRole {
    pub id: Uuid,
    pub service_id: Uuid,
    pub kind: RoleKind,
    pub name: String,
    pub impact: Impact,
    pub requirement: Requirement,
    /// How many monitors must work; only read when the requirement is `Custom`.
    pub min_up: Option<i32>,
    /// Run by another party, such as a hosted bucket or a payment provider.
    #[default]
    pub external: bool,
    #[default]
    pub position: i32,

    #[belongs_to]
    pub service: BelongsTo<Service>,
    #[has_many]
    pub members: HasMany<ServiceRoleMember>,
}

impl ServiceRole {
    /// Whether the role is described the same, whoever plays it.
    pub fn reads_like(&self, other: &ServiceRole) -> bool {
        let description = |role: &ServiceRole| {
            (
                role.kind,
                role.name.clone(),
                role.impact,
                role.requirement,
                role.min_up,
                role.external,
                role.position,
            )
        };

        description(self) == description(other)
    }
}

#[model]
pub struct ServiceRoleMember {
    pub id: Uuid,
    pub service_role_id: Uuid,
    pub monitor_id: Uuid,
    /// The role is down whenever this monitor is, however many others still work.
    #[default]
    pub is_primary: bool,

    #[belongs_to]
    pub service_role: BelongsTo<ServiceRole>,
    #[belongs_to]
    pub monitor: BelongsTo<Monitor>,
}

/// One service needing another, such as a webshop its database. It is kept with the service that depends.
#[model]
pub struct ServiceDependency {
    pub id: Uuid,
    pub service_id: Uuid,
    pub depends_on_service_id: Uuid,
    /// What the other service being down means for this one.
    pub impact: Impact,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum RoleKind {
    /// The check on the address a visitor uses, which catches a service that is broken while every part works.
    FrontDoor,
    LoadBalancer,
    Frontend,
    AppServer,
    Api,
    Database,
    Cache,
    Queue,
    Workers,
    Storage,
    Other,
}

impl RoleKind {
    pub const ALL: [RoleKind; 11] = [
        RoleKind::FrontDoor,
        RoleKind::LoadBalancer,
        RoleKind::Frontend,
        RoleKind::AppServer,
        RoleKind::Api,
        RoleKind::Database,
        RoleKind::Cache,
        RoleKind::Queue,
        RoleKind::Workers,
        RoleKind::Storage,
        RoleKind::Other,
    ];

    pub fn label(self) -> &'static str {
        match self {
            RoleKind::FrontDoor => "Front door",
            RoleKind::LoadBalancer => "Load balancer",
            RoleKind::Frontend => "Front-end",
            RoleKind::AppServer => "App server",
            RoleKind::Api => "API",
            RoleKind::Database => "Database",
            RoleKind::Cache => "Cache",
            RoleKind::Queue => "Queue",
            RoleKind::Workers => "Workers",
            RoleKind::Storage => "Storage",
            RoleKind::Other => "Other",
        }
    }

    /// What losing a part of this kind usually means for the service.
    pub fn default_impact(self) -> Impact {
        match self {
            RoleKind::Cache | RoleKind::Queue | RoleKind::Workers | RoleKind::Storage => Impact::Supporting,
            _ => Impact::Critical,
        }
    }

    /// How many of `monitors` a part of this kind usually needs.
    pub fn default_requirement(self, monitors: usize) -> Requirement {
        match self {
            RoleKind::Database if monitors >= 3 => Requirement::Quorum,
            RoleKind::FrontDoor | RoleKind::Database | RoleKind::Storage | RoleKind::Other => Requirement::All,
            _ => Requirement::Redundant,
        }
    }
}

/// What a role, or a service this one depends on, being down means for the service.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum Impact {
    /// The service does not work without it.
    Critical,
    /// The service works less well without it.
    Supporting,
}

/// How many of a role's monitors must work.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum Requirement {
    /// One is enough.
    Redundant,
    /// More than half.
    Quorum,
    /// The number in `min_up`.
    Custom,
    All,
}

impl Requirement {
    /// How many of `monitors` must work. A custom number never asks for more than there are.
    pub fn minimum(self, min_up: Option<i32>, monitors: usize) -> usize {
        let minimum = match self {
            Requirement::Redundant => 1,
            Requirement::Quorum => monitors / 2 + 1,
            Requirement::Custom => usize::try_from(min_up.unwrap_or(1)).unwrap_or(1),
            Requirement::All => monitors,
        };

        minimum.clamp(1, monitors.max(1))
    }
}

/// How a service or one of its roles reads, ordered from least to most alarming.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum ServiceStatus {
    Pending,
    Up,
    Paused,
    Maintenance,
    /// Everything works, but a monitor is out and the next failure may be an outage.
    AtRisk,
    /// Works, but visitors notice: something is slow or a supporting part is out.
    Degraded,
    Down,
}

#[factory(Service)]
pub struct ServiceFactory;

impl ServiceFactory {
    fn definition(_fake: &mut Faker) -> impl IntoCreate<Service> {
        create!(Service {
            name: laravel::str::random(12).to_lowercase(),
            measured_since: laravel::now(),
        })
    }
}

#[factory(ServiceRole)]
pub struct ServiceRoleFactory;

impl ServiceRoleFactory {
    fn definition(_fake: &mut Faker) -> impl IntoCreate<ServiceRole> {
        create!(ServiceRole {
            service: Service::factory(),
            kind: RoleKind::Other,
            name: "Other",
            impact: Impact::Critical,
            requirement: Requirement::All,
        })
    }
}
