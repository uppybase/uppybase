use std::collections::HashMap;

use laravel::auth::{Authenticatable, RememberToken};
use laravel::crypt::Encrypted;
use laravel::db;
use laravel::hash::PasswordHash;
use laravel::mail::Address;
use laravel::model::{Faker, IntoCreate, create, factory, model, update};
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

use crate::support::two_factor;

#[model]
#[derive(Authenticatable)]
pub struct User {
    pub id: Uuid,
    pub name: String,
    pub email: String,
    pub email_verified_at: Option<Timestamp>,
    #[serde(skip)]
    pub password: PasswordHash,
    #[serde(skip)]
    pub remember_token: Option<RememberToken>,
    #[default]
    pub role: Role,
    /// Set as soon as someone starts turning on two-factor authentication; it only counts once confirmed.
    #[serde(skip)]
    pub two_factor_secret: Option<Encrypted<String>>,
    #[serde(skip)]
    pub two_factor_recovery_codes: Option<Encrypted<Vec<String>>>,
    pub two_factor_confirmed_at: Option<Timestamp>,
    /// The time step of the last code that was accepted, so that code can't be used twice.
    #[serde(skip)]
    pub two_factor_last_step: Option<i64>,
    /// When this admin put the getting-started list away.
    #[serde(skip)]
    pub onboarding_dismissed_at: Option<Timestamp>,
    /// The IANA time zone times are shown in; `None` follows the device the person is on.
    pub timezone: Option<String>,
    #[default]
    pub clock: Clock,
    /// Where signing in leads when the person was not on their way somewhere else.
    #[default]
    pub start_page: StartPage,
    /// How the person left the list of monitors.
    #[serde(skip)]
    pub monitor_list: Option<MonitorList>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Manages monitors, channels, status pages and people.
    Admin,
    /// Sees everything on the dashboard but changes nothing.
    Viewer,
}

/// Whether times of day run to 12 or to 24.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, Enum)]
pub enum Clock {
    /// Whatever is usual in the person's language.
    #[default]
    #[serde(rename = "auto")]
    Auto,
    #[serde(rename = "12h")]
    Twelve,
    #[serde(rename = "24h")]
    TwentyFour,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum StartPage {
    #[default]
    Dashboard,
    Monitors,
    Services,
    Incidents,
}

/// Only what the person chose. The rest depends on how many monitors there are.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, db::Json)]
#[serde(default)]
pub struct MonitorList {
    pub sort: Option<MonitorSort>,
    /// Whether a group is open, by its id. The nil id is for the monitors in none.
    pub groups: HashMap<Uuid, bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum MonitorSort {
    Name,
    Status,
    Response,
    Uptime,
}

impl User {
    pub fn is_admin(&self) -> bool {
        self.role == Role::Admin
    }

    pub fn has_two_factor(&self) -> bool {
        self.two_factor_confirmed_at.is_some()
    }

    pub async fn disable_two_factor(&mut self) -> laravel::Result<()> {
        update!(self {
            two_factor_secret: None::<String>,
            two_factor_recovery_codes: None::<Vec<String>>,
            two_factor_confirmed_at: None::<Timestamp>,
            two_factor_last_step: None::<i64>,
        })
        .await?;

        Ok(())
    }

    /// Checks a code from the authenticator app, or a recovery code, and uses it up.
    pub async fn redeem_two_factor_code(&self, code: &str) -> laravel::Result<bool> {
        let id = self.id;
        let code = code.trim();

        // The row stays locked until the code is used up, so two requests can't both spend it...
        db::transaction(async |_| {
            let Some(user) = User::query().filter(User::id.eq(id)).lock_for_update().first().await? else {
                return Ok(false);
            };
            let Some(secret) = user.two_factor_secret.as_ref().filter(|_| user.has_two_factor()) else {
                return Ok(false);
            };
            let users = User::query().filter(User::id.eq(id));

            if let Some(step) = two_factor::verify(secret, code, laravel::now().timestamp(), user.two_factor_last_step)
            {
                users.update().two_factor_last_step(step).await?;
                return Ok(true);
            }

            let mut codes = user
                .two_factor_recovery_codes
                .map(Encrypted::into_inner)
                .unwrap_or_default();
            let Some(index) = two_factor::find_recovery_code(&codes, code) else {
                return Ok(false);
            };
            codes.remove(index);
            users.update().two_factor_recovery_codes(codes).await?;

            Ok(true)
        })
        .await
    }
}

impl From<&User> for Address {
    fn from(user: &User) -> Self {
        Address::new(&user.email).with_name(&user.name)
    }
}

#[factory(User)]
pub struct UserFactory;

impl UserFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<User> {
        create!(User {
            name: fake.name(),
            email: fake.unique().email(),
            email_verified_at: laravel::now(),
            password: "password",
            role: Role::Admin,
        })
    }

    pub fn viewer(self) -> Self {
        self.state(|user, _| user.role(Role::Viewer))
    }

    pub fn with_two_factor(self, secret: &str, recovery_codes: &[&str]) -> Self {
        let secret = secret.to_owned();
        let codes: Vec<String> = recovery_codes.iter().map(ToString::to_string).collect();

        self.state(move |user, _| {
            user.two_factor_secret(secret.clone())
                .two_factor_recovery_codes(codes.clone())
                .two_factor_confirmed_at(laravel::now())
        })
    }

    pub fn unverified(self) -> Self {
        self.state(|user, _| user.email_verified_at(None::<Timestamp>))
    }
}
