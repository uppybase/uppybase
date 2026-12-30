use laravel::db;
use laravel::model::{row, update};
use laravel::prelude::*;
use laravel::str::Uuid;

use crate::actions::names;
use crate::models::{Tag, TagColor};

/// A tag as a person or API client names it. A name nobody used before creates the tag.
#[laravel::input]
#[derive(Clone)]
pub struct TagChoice {
    #[validate(required, max_length(32))]
    pub name: String,
    pub color: Option<TagColor>,
}

/// The tags that were chosen, and whether choosing them gave one another color.
pub struct Chosen {
    pub ids: Vec<Uuid>,
    pub recolored: bool,
}

/// The chosen tags, matched by name regardless of case. A chosen color recolors the tag everywhere.
pub async fn resolve(choices: Vec<TagChoice>) -> laravel::Result<Chosen> {
    db::transaction(async |_| {
        let mut chosen: Vec<(Tag, Option<TagColor>)> = Vec::new();

        for choice in choices.iter().filter(|choice| !choice.name.trim().is_empty()) {
            let tag = Box::pin(find_or_create(&choice.name, choice.color)).await?;

            match chosen.iter_mut().find(|(known, _)| known.id == tag.id) {
                Some((_, color)) => *color = choice.color.or(*color),
                None => chosen.push((tag, choice.color)),
            }
        }

        let ids = chosen.iter().map(|(tag, _)| tag.id).collect();
        let mut recolored = false;

        // Always in the same order, so two who recolor the same tags never wait for each other...
        chosen.sort_by_key(|(tag, _)| tag.id);

        for (mut tag, color) in chosen {
            if let Some(color) = color.filter(|color| *color != tag.color) {
                update!(tag { color }).await?;
                recolored = true;
            }
        }

        Ok(Chosen { ids, recolored })
    })
    .await
}

async fn find_or_create(name: &str, color: Option<TagColor>) -> laravel::Result<Tag> {
    if let Some(tag) = named(name).await? {
        return Ok(tag);
    }

    names::lock().await?;

    if let Some(tag) = named(name).await? {
        return Ok(tag);
    }

    let name = name.trim();
    let color = color.unwrap_or_else(|| TagColor::for_name(name));
    Tag::upsert(row!([Tag { name, color }]), [Tag::name], [Tag::name]).await?;

    Tag::first_where(Tag::name.eq(name)).await?.or_abort(500)
}

/// The tag that already goes by this name, if any. Names are unique regardless of case.
pub async fn named(name: &str) -> laravel::Result<Option<Tag>> {
    let tags = Tag::query().order_by(Tag::id.asc()).get().await?;

    Ok(names::find(tags, name, |tag| &tag.name))
}
