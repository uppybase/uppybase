use laravel::mail as mailer;
use laravel::prelude::*;

use crate::http::handlers::accepted_invitations;
use crate::mail::{self, TeamInvitation};
use crate::models::{Invitation, User};

/// Emails the invitee their link and returns it, so whoever invited them can also share it by hand.
pub async fn send(invitation: &Invitation, token: &str, inviter: &User) -> laravel::Result<String> {
    let url = route!(accepted_invitations::create, token)?;

    mailer::to(&invitation.email)
        .queue(TeamInvitation {
            sender: mail::sender().await?,
            inviter: inviter.name.clone(),
            role: invitation.role,
            url: url.clone(),
        })
        .await?;

    Ok(url)
}
