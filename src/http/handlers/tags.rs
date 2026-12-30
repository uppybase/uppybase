use laravel::db;
use laravel::inertia::{self, Page, props};
use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::validation::invalid;
use serde_json::{Value, json};

use crate::actions::logs::{self, Event};
use crate::actions::names;
use crate::actions::tags;
use crate::http::toast;
use crate::models::{Tag, TagColor};

#[laravel::input]
#[validate(authenticated)]
pub struct TagForm {
    #[validate(required, max_length(32))]
    name: String,
    color: TagColor,
}

pub async fn index() -> laravel::Result<Page> {
    let tags = Tag::query()
        .with_count(Tag::monitors)
        .order_by(Tag::name.asc())
        .order_by(Tag::id.asc())
        .get()
        .await?;

    let tags: Vec<Value> = tags
        .iter()
        .map(|tag| {
            json!({
                "id": tag.id,
                "name": tag.name,
                "color": tag.color,
                "monitors_count": tag.monitors.count(),
            })
        })
        .collect();

    Ok(inertia::render("settings/Tags", props! { tags }))
}

pub async fn store(Valid(form): Valid<TagForm>) -> laravel::Result<Redirect> {
    db::transaction(async |_| {
        names::lock().await?;

        let name = form.name.trim();
        ensure_name_is_free(name, None).await?;

        let tag = create!(Tag {
            name,
            color: form.color
        })
        .await?;
        logs::record(Event::TagCreated).on(&tag).await?;

        toast::success("tag_created", name)?;

        Ok(redirect!(index))
    })
    .await
}

pub async fn update(mut tag: Tag, Valid(form): Valid<TagForm>) -> laravel::Result<Redirect> {
    db::transaction(async |_| {
        names::lock().await?;

        let name = form.name.trim();
        ensure_name_is_free(name, Some(tag.id)).await?;

        update!(tag {
            name,
            color: form.color
        })
        .await?;

        logs::record(Event::TagUpdated).on(&tag).await?;
        toast::success("tag_updated", &tag.name)?;

        Ok(redirect!(index))
    })
    .await
}

/// Monitors keep running untouched; they only stop wearing the tag.
pub async fn destroy(tag: Tag) -> laravel::Result<Redirect> {
    let entry = logs::record(Event::TagDeleted).on(&tag);
    toast::success("tag_deleted", &tag.name)?;
    tag.delete().await?;
    entry.await?;

    Ok(redirect!(index))
}

async fn ensure_name_is_free(name: &str, except: Option<Uuid>) -> laravel::Result<()> {
    if tags::named(name).await?.is_some_and(|tag| Some(tag.id) != except) {
        invalid!(name => "Another tag already has this name.");
    }

    Ok(())
}
