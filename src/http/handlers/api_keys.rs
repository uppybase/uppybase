use laravel::inertia::{self, Page, props};
use laravel::model::create;
use laravel::prelude::*;
use laravel::validation::invalid;
use serde::{Deserialize, Serialize};

use crate::actions::logs::{self, Event};
use crate::http::toast;
use crate::models::{ApiAccess, ApiKey, KeyLifetime, User};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum KeyOwner {
    Team,
    Personal,
}

#[laravel::input]
#[validate(authenticated)]
pub struct NewApiKey {
    #[validate(required, max_length(255))]
    name: String,
    owner: KeyOwner,
    access: ApiAccess,
    lifetime: KeyLifetime,
}

pub async fn index(Authenticated(user): Authenticated<User>) -> laravel::Result<Page> {
    let personal_keys = ApiKey::query()
        .filter(ApiKey::user_id.eq(user.id))
        .order_by(ApiKey::created_at.desc())
        .order_by(ApiKey::id.desc())
        .get()
        .await?;

    let (team_keys, member_keys) = if user.is_admin() {
        let team_keys = ApiKey::query()
            .filter(ApiKey::user_id.is_null())
            .with(ApiKey::created_by)
            .order_by(ApiKey::created_at.desc())
            .order_by(ApiKey::id.desc())
            .get()
            .await?;
        let member_keys = ApiKey::query()
            .filter(ApiKey::user_id.is_not_null() & ApiKey::user_id.ne(user.id))
            .with(ApiKey::user)
            .order_by(ApiKey::created_at.desc())
            .order_by(ApiKey::id.desc())
            .get()
            .await?;

        (team_keys, member_keys)
    } else {
        (Vec::new(), Vec::new())
    };

    Ok(inertia::render(
        "settings/ApiKeys",
        props! { personal_keys, team_keys, member_keys, can_manage_team_keys => user.is_admin() },
    ))
}

pub async fn store(
    Authenticated(user): Authenticated<User>,
    Valid(form): Valid<NewApiKey>,
) -> laravel::Result<Redirect> {
    if form.owner == KeyOwner::Team && !user.is_admin() {
        invalid!(owner => "Only admins can create team keys.");
    }

    if form.access == ApiAccess::Write && !user.is_admin() {
        invalid!(access => "Viewers can only create read-only keys.");
    }

    let token = ApiKey::generate_token();
    let user_id = (form.owner == KeyOwner::Personal).then_some(user.id);

    let key = create!(ApiKey {
        user_id,
        created_by_id: user.id,
        name: &form.name,
        token_hash: ApiKey::hash(&token),
        token_prefix: ApiKey::prefix(&token),
        access: form.access,
        expires_at: form.lifetime.expires_at(),
    })
    .await?;
    logs::record(Event::ApiKeyCreated)
        .on(&key)
        .with("access", key.access)
        .with("team", key.is_team())
        .await?;

    // The token exists only in this one response; afterwards only its hash is known...
    inertia::flash("apiKey", serde_json::json!({ "name": form.name, "token": token }))?;

    Ok(redirect!(index))
}

pub async fn destroy(Authenticated(user): Authenticated<User>, api_key: ApiKey) -> laravel::Result<Redirect> {
    // Admins may revoke anyone's key, such as one that leaked, but only the owner may rotate a personal one...
    if api_key.user_id != Some(user.id) && !user.is_admin() {
        return Err(laravel::abort(404));
    }

    let entry = logs::record(Event::ApiKeyRevoked).on(&api_key);
    toast::success("api_key_deleted", &api_key.name)?;
    api_key.delete().await?;
    entry.await?;

    Ok(redirect!(index))
}
