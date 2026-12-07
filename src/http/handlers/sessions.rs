use std::net::IpAddr;

use laravel::auth::Auth;
use laravel::hash::Password;
use laravel::inertia::{self, Inertia, props};
use laravel::prelude::*;
use laravel::rate_limit::{self, Limit};
use laravel::validation::{ValidRequest, invalid};

use crate::http::handlers::{dashboard, setup, two_factor_challenges};
use crate::models::User;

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

pub async fn store(auth: Auth<User>, session: Session, login: ValidRequest<Login>) -> laravel::Result<Redirect> {
    let key = throttle_key(&login.email, login.request().ip());

    rate_limit::check(&key, LOGIN_LIMIT).await??;

    let Some(user) = auth.validate(&login.email, &login.password).await? else {
        rate_limit::hit(&key, LOGIN_LIMIT).await?;
        invalid!(email => "These credentials do not match our records.");
    };

    // The counter is only cleared once the second step succeeds, so knowing the password doesn't reset it...
    if user.has_two_factor() {
        two_factor_challenges::begin(&session, &user, login.remember)?;

        return Ok(redirect!(two_factor_challenges::create));
    }

    rate_limit::clear(&key).await?;
    auth.login(&user).remember(login.remember).await?;

    Ok(Redirect::intended(dashboard::show, ()))
}

pub async fn destroy(auth: Auth<User>, inertia: Inertia) -> laravel::Result<Redirect> {
    auth.logout().await?;

    inertia.clear_history();

    Ok(redirect!(create))
}

pub fn throttle_key(email: &str, ip: IpAddr) -> String {
    format!("login:{email}|{ip}")
}
