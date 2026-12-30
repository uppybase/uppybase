use laravel::db;
use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::str::Uuid;

use crate::actions::logs::{self, Event};
use crate::actions::tags;
use crate::http::handlers::api::name_taken;
use crate::models::{Tag, TagColor};

#[laravel::input]
#[validate(authenticated)]
pub struct TagInput {
    #[validate(required, max_length(32))]
    name: String,
    /// Left out, a new tag gets the color that goes with its name and an existing one keeps its own.
    color: Option<TagColor>,
}

/// Every tag, by name.
pub async fn index() -> laravel::Result<Json<Vec<Tag>>> {
    let tags = Tag::query()
        .order_by(Tag::name.asc())
        .order_by(Tag::id.asc())
        .get()
        .await?;

    Ok(Json(tags))
}

pub async fn store(Valid(form): Valid<TagInput>) -> laravel::Result<Response> {
    let name = form.name.trim();

    if let Some(conflict) = conflict(name, None).await? {
        return Ok(conflict);
    }

    let color = form.color.unwrap_or_else(|| TagColor::for_name(name));
    let tag = match create!(Tag { name, color }).await {
        // Another request took the name after the look above...
        Err(error) if db::is_unique_violation(&error) => return conflict(name, None).await?.ok_or(error),
        created => created?,
    };
    logs::record(Event::TagCreated).on(&tag).await?;

    Ok((StatusCode::CREATED, Json(tag)).into_response())
}

pub async fn show(tag: Tag) -> Json<Tag> {
    Json(tag)
}

pub async fn update(mut tag: Tag, Valid(form): Valid<TagInput>) -> laravel::Result<Response> {
    let name = form.name.trim();
    let color = form.color.unwrap_or(tag.color);

    if tag.name == name && tag.color == color {
        return Ok(Json(tag).into_response());
    }

    if let Some(conflict) = conflict(name, Some(tag.id)).await? {
        return Ok(conflict);
    }

    match update!(tag { name, color }).await {
        Err(error) if db::is_unique_violation(&error) => return conflict(name, Some(tag.id)).await?.ok_or(error),
        updated => updated?,
    };
    logs::record(Event::TagUpdated).on(&tag).await?;

    Ok(Json(tag).into_response())
}

/// Monitors keep running untouched; they only stop wearing the tag.
pub async fn destroy(tag: Tag) -> laravel::Result<StatusCode> {
    let entry = logs::record(Event::TagDeleted).on(&tag);
    tag.delete().await?;
    entry.await?;

    Ok(StatusCode::NO_CONTENT)
}

async fn conflict(name: &str, except: Option<Uuid>) -> laravel::Result<Option<Response>> {
    let taken = tags::named(name).await?.filter(|tag| Some(tag.id) != except);

    Ok(taken.map(|tag| name_taken("Another tag already has this name.", tag.id)))
}
