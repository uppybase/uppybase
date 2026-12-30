//! The filters of the lists. A filter that cannot be read is refused: ignored, it would list everything, and a script that
//! deletes what it finds would delete it all.

use laravel::str::Uuid;
use laravel::validation::{Sometimes, invalid};

use crate::actions::names;
use crate::models::ManagedByFilter;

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

pub fn text<'a>(field: &str, filter: &'a Sometimes<Option<String>>) -> laravel::Result<Option<&'a str>> {
    match filter.present() {
        Some(Some(value)) => Ok(Some(value)),
        Some(None) => invalid!(field.to_string() => format!("Give the {field} filter a value, or leave it out.")),
        None => Ok(None),
    }
}

pub fn managed_by(filter: &Sometimes<Option<String>>) -> laravel::Result<Option<ManagedByFilter>> {
    Ok(text("managed_by", filter)?.map(ManagedByFilter::parse))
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
