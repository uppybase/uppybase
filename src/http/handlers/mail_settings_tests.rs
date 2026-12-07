use laravel::mail as mailer;
use laravel::prelude::*;

use crate::actions::logs::{self, Event};
use crate::http::toast;
use crate::mail::{self, TestMail};
use crate::models::User;

/// Sends through whatever is active, stored settings or `.env`, to the admin who asked.
pub async fn store(Authenticated(user): Authenticated<User>) -> laravel::Result<Redirect> {
    let sender = mail::sender().await?;

    let result = mailer::to(&user).send(TestMail { sender }).await;
    logs::record(Event::MailTested)
        .with("delivered", result.is_ok())
        .await?;

    match result {
        Ok(_) => toast::success("mail_test_sent", &user.email)?,
        Err(error) => toast::error("mail_test_failed", &user.email, error)?,
    }

    Ok(Redirect::back())
}
