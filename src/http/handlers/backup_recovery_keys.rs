use laravel::hash::Password;
use laravel::prelude::*;
use laravel::validation::invalid;
use serde_json::json;

use crate::actions::logs::{self, Event};
use crate::models::User;

#[laravel::input]
#[validate(authenticated)]
pub struct Confirmation {
    #[validate(required, current_password)]
    password: Password,
    #[validate(max_length(64))]
    code: Option<String>,
}

/// Shows `APP_KEY` once, so it can be kept with the backups it is needed to read.
///
/// The key decrypts every stored secret, so a signed-in session alone is not enough to see it.
pub async fn store(
    Authenticated(user): Authenticated<User>,
    Valid(form): Valid<Confirmation>,
) -> laravel::Result<Response> {
    if user.has_two_factor() {
        let is_confirmed = match &form.code {
            Some(code) => user.redeem_two_factor_code(code).await?,
            None => false,
        };

        if !is_confirmed {
            invalid!(code => "Enter a code from your authenticator app, or a recovery code.");
        }
    }

    let Some(key) = &laravel::config().app.key else {
        return Err(laravel::abort(404));
    };

    logs::record(Event::RecoveryKeyRevealed).await?;

    // Answered directly rather than flashed, so the key is never written to the session store.
    Ok(Json(json!({ "key": key }))
        .with_headers([("Cache-Control", "no-store")])
        .into_response())
}
