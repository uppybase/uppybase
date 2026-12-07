use laravel::auth::Auth;
use laravel::inertia::{self, props};
use laravel::prelude::*;
use laravel::rate_limit;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use laravel::validation::{ValidRequest, invalid};
use serde::{Deserialize, Serialize};

use crate::actions::logs::{self, Actor, Event};
use crate::http::handlers::dashboard;
use crate::http::handlers::sessions::{self, LOGIN_LIMIT};
use crate::models::User;

const PENDING: &str = "two_factor_login";

#[laravel::input]
#[validate(anyone)]
pub struct Challenge {
    #[validate(required, max_length(64))]
    code: String,
}

/// Someone whose password was right but who hasn't entered their code yet. This is not a login.
#[derive(Serialize, Deserialize)]
struct PendingLogin {
    user_id: Uuid,
    email: String,
    remember: bool,
    expires_at: Timestamp,
}

pub fn begin(session: &Session, user: &User, remember: bool) -> laravel::Result<()> {
    session.regenerate()?;
    session.put(
        PENDING,
        PendingLogin {
            user_id: user.id,
            email: user.email.clone(),
            remember,
            expires_at: laravel::now().plus(5.minutes()).timestamp(),
        },
    );

    Ok(())
}

pub async fn create(session: Session) -> laravel::Result<Response> {
    if pending(&session).is_none() {
        return Ok(redirect!(sessions::create).into_response());
    }

    Ok(inertia::render("auth/TwoFactorChallenge", props! {}).into_response())
}

pub async fn store(
    auth: Auth<User>,
    session: Session,
    challenge: ValidRequest<Challenge>,
) -> laravel::Result<Redirect> {
    let Some(pending) = pending(&session) else {
        session.forget(PENDING);
        inertia::flash("twoFactorExpired", true)?;

        return Ok(redirect!(sessions::create));
    };
    let ip = challenge.request().ip();
    let key = sessions::throttle_key(&pending.email, ip);

    rate_limit::check(&key, LOGIN_LIMIT).await??;

    let user = User::find(pending.user_id).await?;
    let user = match user {
        Some(user) if user.redeem_two_factor_code(&challenge.code).await? => user,
        user => {
            rate_limit::hit(&key, LOGIN_LIMIT).await?;

            if let Some(user) = user {
                logs::record(Event::SignInFailed)
                    .by(Actor::unknown(ip))
                    .on(&user)
                    .with("step", "two_factor")
                    .await?;
            }

            invalid!(code => "This code is not valid.");
        }
    };

    session.forget(PENDING);
    rate_limit::clear(&key).await?;
    auth.login(&user).remember(pending.remember).await?;
    logs::record(Event::SignedIn).by(Actor::user(&user, ip)).await?;

    Ok(Redirect::intended(dashboard::show, ()))
}

fn pending(session: &Session) -> Option<PendingLogin> {
    session
        .get::<PendingLogin>(PENDING)
        .filter(|pending| pending.expires_at > laravel::now().timestamp())
}
