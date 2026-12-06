use laravel::model::{Faker, HasMany, IntoCreate, create, factory, model};
use laravel::str::Uuid;

use crate::models::{Monitor, TagColor};

/// Where the monitored service runs, such as production or staging. A monitor has at most one.
#[model]
pub struct MonitorEnvironment {
    pub id: Uuid,
    pub name: String,
    /// Drawn from the tag palette, so a badge never reads as a status.
    #[default]
    pub color: TagColor,

    #[has_many(foreign_key = "environment_id")]
    pub monitors: HasMany<Monitor>,
}

#[factory(MonitorEnvironment)]
pub struct MonitorEnvironmentFactory;

impl MonitorEnvironmentFactory {
    fn definition(_fake: &mut Faker) -> impl IntoCreate<MonitorEnvironment> {
        create!(MonitorEnvironment {
            name: laravel::str::random(12).to_lowercase(),
        })
    }
}
