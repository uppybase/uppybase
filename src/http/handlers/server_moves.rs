use laravel::hash::Password;
use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::validation::invalid;
use serde_json::json;

use crate::actions::takeover::{self, Link, Progress};
use crate::actions::{installation, moves, relay};
use crate::http::toast;
use crate::models::User;

#[laravel::input]
#[validate(authenticated)]
pub struct Confirmation {
    #[validate(required, current_password)]
    password: Password,
    #[validate(max_length(64))]
    code: Option<String>,
}

pub async fn show(Authenticated(user): Authenticated<User>) -> laravel::Result<Page> {
    let server_move = moves::latest().await?;
    // Asked first, because asking is also what ends the passing on when its time is up.
    let passes_on = relay::destination().await?.is_some();
    let passes_on_until = server_move
        .as_ref()
        .filter(|_| passes_on)
        .and_then(relay::passes_on_until);

    Ok(inertia::render(
        "settings/Move",
        props! {
            server_move => server_move,
            // Until when this server passes on what still reaches it, after a move away from it.
            passes_on_until => passes_on_until,
            // Set on the server a move goes to: where it copies from.
            copies_from => Link::current().await?.map(|link| link.from),
            // Set once this server took the work over, until the move is closed.
            took_over_from => Link::arrived().await?.map(|link| link.from),
            progress => Progress::current().await?,
            role => installation::role().await?,
            address => laravel::config().app.url.trim_end_matches('/'),
            confirms_with_code => user.has_two_factor(),
        },
    ))
}

/// Prepares a move and shows its pairing code once.
///
/// The code lets another server copy everything this one holds, so a signed-in session alone is
/// not enough to make one.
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

    let code = match moves::prepare(&user).await? {
        Ok((_, code)) => code,
        Err(refused) => invalid!(password => refused.to_string()),
    };

    // Answered directly rather than flashed, so the code is never written to the session store.
    Ok(Json(json!({ "code": code }))
        .with_headers([("Cache-Control", "no-store")])
        .into_response())
}

pub async fn destroy() -> laravel::Result<Redirect> {
    if let Some(link) = Link::current().await? {
        match takeover::cancel(&link).await {
            Ok(()) => toast::success("move_cancelled", "")?,
            Err(error) => toast::warning("move_cancelled_here", &error.to_string())?,
        }
    } else if let Some(server_move) = moves::open().await? {
        moves::cancel(server_move).await?;
        toast::success("move_cancelled", "")?;
    }

    Ok(redirect!(show))
}
