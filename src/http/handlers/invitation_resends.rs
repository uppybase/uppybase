use laravel::model::update;
use laravel::prelude::*;

use crate::actions::invitations;
use crate::actions::logs::{self, Event};
use crate::http::handlers::users;
use crate::http::toast;
use crate::models::{Invitation, User};

/// Only the token's hash is kept, so resending issues a new link and the earlier one stops working.
pub async fn store(
    Authenticated(inviter): Authenticated<User>,
    mut invitation: Invitation,
) -> laravel::Result<Redirect> {
    let token = laravel::str::random(48);

    update!(invitation {
        token_hash: Invitation::hash(&token),
        expires_at: laravel::now().plus(7.days()),
    })
    .await?;

    invitations::send(&invitation, &token, &inviter).await?;

    logs::record(Event::InvitationResent).on(&invitation).await?;
    toast::success("invitation_resent", &invitation.email)?;

    Ok(redirect!(users::index))
}
