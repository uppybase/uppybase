use laravel::inertia::{self, Page, props};
use laravel::model::update;
use laravel::prelude::*;
use laravel::validation::invalid;

use crate::actions::logs::{self, Event};
use crate::http::toast;
use crate::models::{Invitation, Role, User};

#[laravel::input]
#[validate(authenticated)]
pub struct RoleChange {
    role: Role,
}

pub async fn index() -> laravel::Result<Page> {
    let users = User::query()
        .order_by(User::name.asc())
        .order_by(User::id.asc())
        .get()
        .await?;
    let invitations = Invitation::query()
        .filter(Invitation::expires_at.gt(laravel::now().timestamp()))
        .order_by(Invitation::created_at.desc())
        .get()
        .await?;

    Ok(inertia::render("settings/Team", props! { users, invitations }))
}

pub async fn update(mut user: User, Valid(form): Valid<RoleChange>) -> laravel::Result<Redirect> {
    if user.is_admin() && form.role != Role::Admin && is_last_admin(&user).await? {
        invalid!(role => "There must be at least one admin.");
    }

    let has_changed = user.role != form.role;
    update!(user { role: form.role }).await?;

    if has_changed {
        logs::record(Event::UserRoleChanged)
            .on(&user)
            .with("role", form.role)
            .await?;
    }

    toast::success("user_updated", &user.name)?;

    Ok(redirect!(index))
}

pub async fn destroy(Authenticated(current): Authenticated<User>, user: User) -> laravel::Result<Redirect> {
    if user.id == current.id {
        laravel::abort!(422, "You cannot remove your own account.");
    }

    if user.is_admin() && is_last_admin(&user).await? {
        laravel::abort!(422, "There must be at least one admin.");
    }

    let entry = logs::record(Event::UserRemoved).on(&user);
    toast::success("user_deleted", &user.name)?;
    user.delete().await?;
    entry.await?;

    Ok(redirect!(index))
}

async fn is_last_admin(user: &User) -> laravel::Result<bool> {
    let others = User::query()
        .filter(User::role.eq(Role::Admin) & User::id.ne(user.id))
        .exists()
        .await?;

    Ok(!others)
}
