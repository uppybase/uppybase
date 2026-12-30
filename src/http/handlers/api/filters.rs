//! The filters of the lists. A filter that cannot be read is refused: ignored, it would list everything, and a script that
//! deletes what it finds would delete it all.

use laravel::db::Condition;
use laravel::model::{Column, Model};
use laravel::str::Uuid;
use laravel::validation::{Sometimes, invalid};

use crate::actions::names;
use crate::models::ManagedBy;

/// The filters of a list of records that only their key and tool tell apart.
#[laravel::query]
pub struct KeyFilters {
    key: Sometimes<Option<String>>,
    managed_by: Sometimes<Option<String>>,
}

impl KeyFilters {
    pub fn key(&self) -> laravel::Result<Option<&str>> {
        text("key", &self.key)
    }

    pub fn managed_by(&self) -> laravel::Result<Option<ManagedByFilter>> {
        managed_by(&self.managed_by)
    }
}

/// A tool, and which of its configurations when only that one is meant.
pub struct ManagedByFilter {
    tool: String,
    scope: Option<String>,
}

impl ManagedByFilter {
    pub fn matches<M: Model>(&self, column: Column<M, Option<ManagedBy>>) -> Condition {
        let tool = column.path("tool").eq(&self.tool);

        match &self.scope {
            Some(scope) => tool & column.path("scope").eq(scope),
            None => tool,
        }
    }

    pub fn is(&self, managed_by: Option<&ManagedBy>) -> bool {
        managed_by.is_some_and(|by| by.tool == self.tool && (self.scope.is_none() || by.scope == self.scope))
    }
}

pub fn text<'a>(field: &str, filter: &'a Sometimes<Option<String>>) -> laravel::Result<Option<&'a str>> {
    match filter.present() {
        Some(Some(value)) => Ok(Some(value)),
        Some(None) => invalid!(field.to_string() => format!("Give the {field} filter a value, or leave it out.")),
        None => Ok(None),
    }
}

/// Reads `tool` or `tool/scope`.
pub fn managed_by(filter: &Sometimes<Option<String>>) -> laravel::Result<Option<ManagedByFilter>> {
    let filter = text("managed_by", filter)?.map(|filter| match filter.split_once('/') {
        Some((tool, scope)) => ManagedByFilter {
            tool: tool.into(),
            scope: Some(scope.into()),
        },
        None => ManagedByFilter {
            tool: filter.into(),
            scope: None,
        },
    });

    Ok(filter)
}

/// The ids of all that go by this name; there can be several that differ only in case.
pub fn ids_named<T>(items: Vec<T>, name: &str, describe: impl Fn(&T) -> (Uuid, &String)) -> Vec<Uuid> {
    items
        .iter()
        .map(describe)
        .filter(|(_, other)| names::is_same(other, name))
        .map(|(id, _)| id)
        .collect()
}
