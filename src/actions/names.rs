//! Names people type, which find what already goes by them regardless of case.

use std::collections::HashMap;

use laravel::db;

/// Any number no other advisory lock uses.
const LOCK: i64 = 7_311_003;

/// Makes everyone else who is about to use up a name wait until this transaction ends, and then see what it made. The
/// unique indexes tell `Shop` from `shop`, and some installations hold both, so they cannot do this. Take this
/// after holding the row that is being saved, never before, or two who save can wait for each other.
pub async fn lock() -> laravel::Result<()> {
    let lock = LOCK;
    db::query!("SELECT pg_advisory_xact_lock({lock})::text")
        .select()
        .await?;

    Ok(())
}

pub fn is_same(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

/// The one that goes by this name. Of several that differ only in case, the one written the same way comes first.
pub fn find<T>(items: Vec<T>, name: &str, name_of: impl Fn(&T) -> &str) -> Option<T> {
    let mut matching: Vec<T> = items.into_iter().filter(|item| is_same(name_of(item), name)).collect();
    let exact = matching.iter().position(|item| name_of(item) == name.trim());

    (!matching.is_empty()).then(|| matching.swap_remove(exact.unwrap_or(0)))
}

/// Things by name, for whoever looks up many. It finds the same one as `find` does.
pub struct Directory<T> {
    items: HashMap<String, Vec<T>>,
    name_of: fn(&T) -> &str,
}

impl<T> Directory<T> {
    pub fn new(items: Vec<T>, name_of: fn(&T) -> &str) -> Self {
        let mut directory = Self {
            items: HashMap::new(),
            name_of,
        };

        for item in items {
            let name = name_of(&item).trim().to_lowercase();
            directory.items.entry(name).or_default().push(item);
        }

        directory
    }

    pub fn find(&self, name: &str) -> Option<&T> {
        let matching = self.items.get(&name.trim().to_lowercase())?;

        matching
            .iter()
            .find(|item| (self.name_of)(item) == name.trim())
            .or_else(|| matching.first())
    }

    pub fn iter(&self) -> impl Iterator<Item = &T> {
        self.items.values().flatten()
    }
}
