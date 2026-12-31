use laravel::prelude::*;
use laravel::validation::{Sometimes, invalid};

use crate::actions::configuration::{self, Export, Kind, Whose};
use crate::http::handlers::api::filters::text;
use crate::models::ManagedBy;

#[laravel::query]
pub struct ConfigurationQuery {
    tool: Sometimes<Option<String>>,
    scope: Sometimes<Option<String>>,
    #[serde(default)]
    unmanaged: bool,
    /// Lists of a document, separated by commas. All of them when left out.
    kinds: Sometimes<Option<String>>,
}

/// What a tool keeps, or what none does, as a document that can be applied.
pub async fn show(Query(query): Query<ConfigurationQuery>) -> laravel::Result<Json<Export>> {
    let tool = text("tool", &query.tool)?;
    let scope = text("scope", &query.scope)?;
    let whose = match (tool, query.unmanaged) {
        (Some(tool), false) => Whose::Kept(ManagedBy {
            tool: tool.to_owned(),
            scope: scope.map(str::to_owned),
        }),
        (None, true) if scope.is_none() => Whose::Unmanaged,
        _ => invalid!(tool => "Say whose records to export: a tool, with its scope if it has one, or unmanaged=true."),
    };
    let kinds = match text("kinds", &query.kinds)? {
        Some(kinds) => read_kinds(kinds)?,
        None => Kind::ALL.to_vec(),
    };

    Ok(Json(configuration::export(whose, &kinds).await?))
}

fn read_kinds(kinds: &str) -> laravel::Result<Vec<Kind>> {
    let mut found = Vec::new();

    for name in kinds.split(',').map(str::trim) {
        match Kind::ALL.into_iter().find(|kind| kind.list() == name) {
            Some(kind) => found.push(kind),
            None => invalid!(kinds => format!("Name one or more of {}.", Kind::ALL.map(Kind::list).join(", "))),
        }
    }

    Ok(found)
}
