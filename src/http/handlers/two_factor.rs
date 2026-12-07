use laravel::hash::Password;
use laravel::inertia;
use laravel::model::update;
use laravel::prelude::*;
use serde_json::json;

use crate::actions::logs::{self, Event};
use crate::http::handlers::security;
use crate::http::toast;
use crate::models::User;
use crate::support::two_factor;

#[laravel::input]
#[validate(authenticated)]
pub struct CurrentPassword {
    #[validate(required, current_password)]
    password: Password,
}

/// Starts turning two-factor authentication on. It stays off until a code confirms the app was set up.
pub async fn store(Authenticated(mut user): Authenticated<User>) -> laravel::Result<Redirect> {
    if user.has_two_factor() {
        return Ok(redirect!(security::show));
    }

    let secret = two_factor::new_secret();
    let uri = two_factor::otpauth_uri(&laravel::config().app.name, &user.email, &secret);

    update!(user {
        two_factor_secret: secret.clone(),
        two_factor_last_step: None::<i64>
    })
    .await?;

    // The secret leaves the server in this one response only...
    inertia::flash(
        "twoFactorSetup",
        json!({ "secret": secret, "qr_code": two_factor::qr_code(&uri)? }),
    )?;

    Ok(redirect!(security::show))
}

/// Asks for the password rather than a code, so someone who lost their device while signed in can still turn it off.
pub async fn destroy(
    Authenticated(mut user): Authenticated<User>,
    Valid(_): Valid<CurrentPassword>,
) -> laravel::Result<Redirect> {
    user.disable_two_factor().await?;

    logs::record(Event::TwoFactorDisabled).await?;
    toast::success("two_factor_disabled", &user.name)?;

    Ok(redirect!(security::show))
}
