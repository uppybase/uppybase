use laravel::db::Json;
use laravel::model::{Faker, HasMany, IntoCreate, create, factory, model};
use laravel::str::Uuid;
use laravel::time::Timestamp;

use crate::models::Monitor;

/// Everything of one customer, project or product. A monitor sits in at most one group, and groups don't nest.
#[model]
pub struct MonitorGroup {
    pub id: Uuid,
    pub name: String,

    #[has_many(foreign_key = "group_id")]
    pub monitors: HasMany<Monitor>,
}

/// That the group is being offboarded, and what that changed so far, so it can be taken back.
#[model]
pub struct GroupOffboarding {
    pub id: Uuid,
    pub group_id: Uuid,
    /// The monitors it paused. Those that were paused already are not in here, as they stay paused.
    pub monitor_ids: Json<Vec<Uuid>>,
    /// The status pages it unpublished.
    pub status_page_ids: Json<Vec<Uuid>>,
    pub started_by: Option<String>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

#[factory(MonitorGroup)]
pub struct MonitorGroupFactory;

impl MonitorGroupFactory {
    fn definition(_fake: &mut Faker) -> impl IntoCreate<MonitorGroup> {
        create!(MonitorGroup {
            name: laravel::str::random(12).to_lowercase(),
        })
    }
}
