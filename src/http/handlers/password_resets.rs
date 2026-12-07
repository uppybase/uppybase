use laravel::auth::Passwords;
use laravel::hash::Password;
use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::validation::ValidRequest;

use crate::actions::logs::{self, Actor, Event};
use crate::http::handlers::sessions;
use crate::http::toast;
use crate::models::User;

#[laravel::input]
#[validate(anyone)]
pub struct NewPassword {
    #[validate(required)]
    token: String,
    #[transform(lowercase)]
    #[validate(required, email)]
    email: String,
    #[validate(required, password, confirmed)]
    password: Password,
}

#[laravel::query]
pub struct ResetLink {
    #[default]
    email: String,
}

#[laravel::auth::page(reset_password)]
pub async fn create(
    passwords: Passwords<User>,
    Params(token): Params<String>,
    Query(ResetLink { email }): Query<ResetLink>,
) -> laravel::Result<Page> {
    let expired = passwords.validate(&email, &token).await?.is_none();

    Ok(inertia::render("auth/ResetPassword", props! { token, email, expired }))
}

/// Signs the person out everywhere but doesn't log them in, so two-factor authentication still asks for its code.
pub async fn store(passwords: Passwords<User>, form: ValidRequest<NewPassword>) -> laravel::Result<Redirect> {
    passwords.reset(&form.email, &form.token, &form.password).await?;

    if let Some(user) = User::first_where(User::email.eq(&form.email)).await? {
        logs::record(Event::PasswordReset)
            .by(Actor::unknown(form.request().ip()))
            .on(&user)
            .await?;
    }

    toast::success("password_reset", &form.email)?;

    Ok(redirect!(sessions::create))
}
