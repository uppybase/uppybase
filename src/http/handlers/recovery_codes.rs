use laravel::inertia;
use laravel::model::update;
use laravel::prelude::*;

use crate::actions::logs::{self, Event};
use crate::http::handlers::security;
use crate::http::handlers::two_factor::CurrentPassword;
use crate::models::User;
use crate::support::two_factor;

/// Replaces every recovery code, used or not, with a fresh set that is shown once.
pub async fn store(
    Authenticated(mut user): Authenticated<User>,
    Valid(_): Valid<CurrentPassword>,
) -> laravel::Result<Redirect> {
    if !user.has_two_factor() {
        return Ok(redirect!(security::show));
    }

    let recovery_codes = two_factor::recovery_codes();

    update!(user {
        two_factor_recovery_codes: recovery_codes.clone()
    })
    .await?;

    logs::record(Event::RecoveryCodesRegenerated).await?;
    inertia::flash("recoveryCodes", &recovery_codes)?;

    Ok(redirect!(security::show))
}
