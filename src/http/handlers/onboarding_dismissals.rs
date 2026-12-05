use laravel::model::update;
use laravel::prelude::*;

use crate::models::User;

pub async fn store(Authenticated(mut user): Authenticated<User>) -> laravel::Result<Redirect> {
    update!(user {
        onboarding_dismissed_at: laravel::now(),
    })
    .await?;

    Ok(Redirect::back())
}
