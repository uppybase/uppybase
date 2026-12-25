use laravel::prelude::*;
use serde_json::{Value, json};

use crate::models::CronSchedule;

const SHOWN: usize = 3;

#[laravel::query]
pub struct ScheduleQuery {
    expression: Option<String>,
    timezone: Option<String>,
}

/// The next moments a cron schedule calls for, so the form can show what someone is typing.
pub async fn show(Query(query): Query<ScheduleQuery>) -> Json<Value> {
    let schedule = CronSchedule {
        expression: query.expression.unwrap_or_default(),
        timezone: query.timezone.unwrap_or_default(),
    };
    let problem = schedule.problem();
    let upcoming = match problem {
        Some(_) => Vec::new(),
        None => schedule.upcoming(laravel::now().timestamp(), SHOWN),
    };

    Json(json!({ "upcoming": upcoming, "problem": problem }))
}
