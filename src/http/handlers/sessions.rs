use std::net::IpAddr;

use laravel::auth::Auth;
use laravel::hash::Password;
use laravel::inertia::{self, Inertia, props};
use laravel::prelude::*;
use laravel::rate_limit::{self, Limit};
use laravel::validation::{ValidRequest, invalid};

use crate::actions::logs::{self, Actor, Event};
use crate::http::handlers::{dashboard, incidents, monitors, services, setup, two_factor_challenges};
use crate::models::{StartPage, User};

/// Wrong passwords and wrong two-factor codes count against the same limit.
pub const LOGIN_LIMIT: Limit = Limit::per_minute(5);

#[laravel::input]
#[validate(anyone)]
pub struct Login {
    #[transform(lowercase)]
    #[validate(required, email)]
    email: String,
    #[validate(required)]
    password: Password,
    #[serde(default)]
    remember: bool,
}

#[laravel::auth::page(login)]
pub async fn create() -> laravel::Result<Response> {
    if !User::query().exists().await? {
        return Ok(redirect!(setup::create).into_response());
    }

    Ok(inertia::render("auth/Login", props! {}).into_response())
}

/// Where a person goes once signed in: the page they were stopped at, or else the start page they chose.
pub fn landing(user: &User) -> Redirect {
    match user.start_page {
        StartPage::Dashboard => Redirect::intended(dashboard::show, ()),
        StartPage::Monitors => Redirect::intended(monitors::index, ()),
        StartPage::Services => Redirect::intended(services::index, ()),
        StartPage::Incidents => Redirect::intended(incidents::index, ()),
    }
}

pub async fn store(auth: Auth<User>, session: Session, login: ValidRequest<Login>) -> laravel::Result<Redirect> {
    let ip = login.request().ip();
    let key = throttle_key(&login.email, &login.request().ip_network());

    rate_limit::check(&key, LOGIN_LIMIT).await??;

    let Some(user) = auth.validate(&login.email, &login.password).await? else {
        rate_limit::hit(&key, LOGIN_LIMIT).await?;
        record_failure(&login.email, ip).await?;
        invalid!(email => "These credentials do not match our records.");
    };

    // The counter is only cleared once the second step succeeds, so knowing the password doesn't reset it...
    if user.has_two_factor() {
        two_factor_challenges::begin(&session, &user, login.remember)?;

        return Ok(redirect!(two_factor_challenges::create));
    }

    rate_limit::clear(&key).await?;
    auth.login(&user).remember(login.remember).await?;
    logs::record(Event::SignedIn).by(Actor::user(&user, ip)).await?;

    Ok(landing(&user))
}

pub async fn destroy(auth: Auth<User>, inertia: Inertia) -> laravel::Result<Redirect> {
    logs::record(Event::SignedOut).await?;
    auth.logout().await?;

    inertia.clear_history();

    Ok(redirect!(create))
}

/// The address that was typed is only kept when it is someone's: people now and then type their password there.
async fn record_failure(email: &str, ip: IpAddr) -> laravel::Result<()> {
    let entry = logs::record(Event::SignInFailed).by(Actor::unknown(ip));

    match User::first_where(User::email.eq(email)).await? {
        Some(user) => entry.on(&user).await,
        None => entry.await,
    }
}

/// Someone with IPv6 has a whole /64 of addresses to try from, so those count as one.
pub fn throttle_key(email: &str, network: &str) -> String {
    format!("login:{email}|{network}")
}
