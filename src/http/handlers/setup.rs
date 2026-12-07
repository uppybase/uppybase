use laravel::auth::Auth;
use laravel::hash::Password;
use laravel::inertia::{self, props};
use laravel::model::create;
use laravel::prelude::*;
use laravel::validation::ValidRequest;

use crate::actions::logs::{self, Actor, Event};
use crate::http::handlers::{sessions, setup_mail};
use crate::models::{Role, User};

#[laravel::input]
#[validate(anyone)]
pub struct NewAdmin {
    #[validate(required, max_length(255))]
    name: String,
    #[transform(lowercase)]
    #[validate(required, email, max_length(255))]
    email: String,
    #[validate(required, password, confirmed)]
    password: Password,
}

pub async fn create() -> laravel::Result<Response> {
    if is_complete().await? {
        return Ok(redirect!(sessions::create).into_response());
    }

    Ok(inertia::render("auth/Setup", props! {}).into_response())
}

pub async fn store(auth: Auth<User>, form: ValidRequest<NewAdmin>) -> laravel::Result<Redirect> {
    if is_complete().await? {
        return Ok(redirect!(sessions::create));
    }

    let admin = create!(User {
        name: &form.name,
        email: &form.email,
        email_verified_at: laravel::now(),
        password: &form.password,
        role: Role::Admin,
    })
    .await?;

    logs::record(Event::SetupCompleted)
        .by(Actor::user(&admin, form.request().ip()))
        .await?;
    auth.login(&admin).await?;

    Ok(redirect!(setup_mail::edit))
}

// Setup is only open while the installation has no users, so it can never create a second admin...
async fn is_complete() -> laravel::Result<bool> {
    User::query().exists().await
}
