use laravel::prelude::*;
use laravel::validation::invalid;

use crate::actions::logs::{self, Event};
use crate::automations::flows::{self, Unpublishable};
use crate::http::handlers::automations::ensure_in_use;
use crate::http::toast;
use crate::models::{Flow, User};

/// Makes the draft what new runs follow, unless something in it still needs fixing.
pub async fn store(Authenticated(user): Authenticated<User>, mut flow: Flow) -> laravel::Result<Redirect> {
    ensure_in_use(&flow)?;

    match flows::publish(&mut flow, Some(user.id)).await? {
        Ok(_) => {}
        Err(Unpublishable::NothingToPublish) => {
            invalid!(graph => "Nothing has changed since this automation was last published.");
        }
        Err(Unpublishable::Issues(issues)) => {
            let message = match issues.len() {
                1 => "Fix the problem in this automation before publishing it.".to_owned(),
                count => format!("Fix the {count} problems in this automation before publishing it."),
            };

            invalid!(graph => message);
        }
    }

    logs::record(Event::AutomationPublished).on(&flow).await?;
    toast::success("automation_published", &flow.name)?;

    Ok(Redirect::back())
}
