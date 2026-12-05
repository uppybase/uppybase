use laravel::auth::Passwords;
use laravel::inertia::{self, Page, props};
use laravel::mail as mailer;
use laravel::prelude::*;

use crate::http::handlers::password_resets;
use crate::mail::{self, ResetPassword};
use crate::models::User;

#[laravel::input]
#[validate(anyone)]
pub struct ForgotPassword {
    #[transform(lowercase)]
    #[validate(required, email)]
    email: String,
}

pub async fn create() -> Page {
    inertia::render("auth/ForgotPassword", props! {})
}

/// Answers the same whether or not the address has an account, so the form can't be used to find out.
pub async fn store(passwords: Passwords<User>, Valid(form): Valid<ForgotPassword>) -> laravel::Result<Redirect> {
    passwords
        .send_reset_link_with(&form.email, async |user, token| {
            let url = route!(password_resets::create, token = &token, email = &form.email)?;

            mailer::to(&user)
                .queue(ResetPassword {
                    sender: mail::sender().await?,
                    name: user.name.clone(),
                    url,
                })
                .await
        })
        .await?;

    inertia::flash("resetLinkSent", true)?;

    Ok(redirect!(create))
}
