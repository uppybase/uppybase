use laravel::auth::Auth;
use laravel::hash::Password;
use laravel::prelude::*;

use crate::actions::logs::{self, Event};
use crate::http::handlers::security;
use crate::http::toast;
use crate::models::User;

#[laravel::input]
#[validate(authenticated)]
pub struct PasswordChange {
    #[validate(required, current_password)]
    current_password: Password,
    #[validate(required, password, confirmed)]
    password: Password,
}

/// Keeps this device signed in and signs out every other session.
pub async fn update(auth: Auth<User>, Valid(form): Valid<PasswordChange>) -> laravel::Result<Redirect> {
    auth.update_password(&form.password).await?;

    logs::record(Event::PasswordChanged).await?;
    toast::success("password_updated", "")?;

    Ok(redirect!(security::show))
}
