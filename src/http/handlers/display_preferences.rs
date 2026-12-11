use laravel::model::update;
use laravel::prelude::*;

use crate::http::toast;
use crate::models::{Clock, User};

/// How a person wants times shown to them. It changes nothing for anyone else.
#[laravel::input]
#[validate(authenticated)]
pub struct DisplayPreferences {
    /// Empty follows the device the person is on.
    #[validate(timezone, label = "time zone")]
    timezone: Option<String>,
    #[validate(required)]
    clock: Clock,
}

pub async fn update(
    Authenticated(mut user): Authenticated<User>,
    Valid(form): Valid<DisplayPreferences>,
) -> laravel::Result<Redirect> {
    update!(user {
        timezone: form.timezone.filter(|zone| !zone.is_empty()),
        clock: form.clock,
    })
    .await?;

    toast::success("display_preferences_updated", &user.name)?;

    Ok(Redirect::back())
}
