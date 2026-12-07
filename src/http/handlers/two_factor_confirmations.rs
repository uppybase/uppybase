use laravel::inertia;
use laravel::model::update;
use laravel::prelude::*;
use laravel::validation::invalid;

use crate::actions::logs::{self, Event};
use crate::http::handlers::security;
use crate::http::toast;
use crate::models::User;
use crate::support::two_factor;

#[laravel::input]
#[validate(authenticated)]
pub struct Confirmation {
    #[validate(required, max_length(16))]
    code: String,
}

pub async fn store(
    Authenticated(mut user): Authenticated<User>,
    Valid(form): Valid<Confirmation>,
) -> laravel::Result<Redirect> {
    let secret = match &user.two_factor_secret {
        Some(secret) if !user.has_two_factor() => secret.to_string(),
        _ => return Ok(redirect!(security::show)),
    };

    let Some(step) = two_factor::verify(&secret, form.code.trim(), laravel::now().timestamp(), None) else {
        invalid!(code => "This code is not valid. Check that the time on your device is correct.");
    };
    let recovery_codes = two_factor::recovery_codes();

    update!(user {
        two_factor_confirmed_at: laravel::now(),
        two_factor_last_step: step,
        two_factor_recovery_codes: recovery_codes.clone(),
    })
    .await?;

    logs::record(Event::TwoFactorEnabled).await?;
    inertia::flash("recoveryCodes", &recovery_codes)?;
    toast::success("two_factor_enabled", &user.name)?;

    Ok(redirect!(security::show))
}
