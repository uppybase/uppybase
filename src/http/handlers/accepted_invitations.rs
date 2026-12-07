use laravel::auth::Auth;
use laravel::hash::Password;
use laravel::inertia::{self, Page, props};
use laravel::model::create;
use laravel::prelude::*;
use laravel::validation::ValidRequest;

use crate::actions::logs::{self, Actor, Event};
use crate::http::handlers::dashboard;
use crate::models::{Invitation, User};

#[laravel::input]
#[validate(anyone)]
pub struct NewAccount {
    #[validate(required, max_length(255))]
    name: String,
    #[validate(required, password, confirmed)]
    password: Password,
}

pub async fn create(Params(token): Params<String>) -> laravel::Result<Page> {
    let invitation = Invitation::open(&token).await?.or_abort(404)?;

    Ok(inertia::render(
        "auth/AcceptInvitation",
        props! { email => invitation.email, token },
    ))
}

pub async fn store(
    auth: Auth<User>,
    Params(token): Params<String>,
    form: ValidRequest<NewAccount>,
) -> laravel::Result<Redirect> {
    let invitation = Invitation::open(&token).await?.or_abort(404)?;

    let user = create!(User {
        name: &form.name,
        email: &invitation.email,
        email_verified_at: laravel::now(),
        password: &form.password,
        role: invitation.role,
    })
    .await?;

    let entry = logs::record(Event::InvitationAccepted)
        .by(Actor::user(&user, form.request().ip()))
        .on(&invitation);
    invitation.delete().await?;
    entry.await?;
    auth.login(&user).await?;

    Ok(redirect!(dashboard::show))
}
