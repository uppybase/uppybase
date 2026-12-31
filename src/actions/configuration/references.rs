//! Which stored record each item of a document is about, and what the keys in it stand for.

use std::collections::{HashMap, HashSet};

use laravel::str::{Uuid, uuid7};

use super::document::{Adopt, Document, Kind};
use super::fields::{Problem, Problems};
use super::item::{Head, Reference};
use super::snapshot::{Record, Snapshot};
use crate::models::ManagedBy;

/// The record an item is about.
#[derive(Clone, Copy, Debug)]
pub enum Target {
    /// A new record, which gets this id. It has one before it is made, so others can refer to it by then.
    New(Uuid),
    Stored(Uuid),
    /// Something is in the way.
    Refused,
}

impl Target {
    pub fn id(self) -> Option<Uuid> {
        match self {
            Target::New(id) | Target::Stored(id) => Some(id),
            Target::Refused => None,
        }
    }

    pub fn stored(self) -> Option<Uuid> {
        match self {
            Target::Stored(id) => Some(id),
            _ => None,
        }
    }
}

/// The records of all items, by kind and in the order of the document.
#[derive(Default)]
pub struct Targets(HashMap<Kind, Vec<Target>>);

impl Targets {
    pub fn find(document: &Document, snapshot: &Snapshot, conflicts: &mut Vec<Problem>) -> Self {
        let mut targets = Self::default();

        for kind in Kind::ALL {
            let finder = Finder::new(document, snapshot.records(kind));
            let mut claimed = HashSet::new();
            let mut find = |head: &Head| match finder.find(head) {
                Ok(None) => Target::New(uuid7()),
                Ok(Some(record)) if claimed.insert(record.id) => Target::Stored(record.id),
                Ok(Some(_)) => {
                    conflicts.push(head.problem(
                        "adopt_id",
                        Some("adopt_conflict"),
                        "Another item is about the same record. Change the keys in two runs.",
                    ));

                    Target::Refused
                }
                Err(conflict) => {
                    conflicts.push(conflict);

                    Target::Refused
                }
            };

            targets
                .0
                .insert(kind, document.heads(kind).into_iter().map(&mut find).collect());
        }

        targets
    }

    pub fn of(&self, kind: Kind) -> &[Target] {
        self.0.get(&kind).map_or(&[], Vec::as_slice)
    }

    /// The stored records that the document is about.
    pub fn stored(&self) -> HashSet<Uuid> {
        let targets = self.0.values().flatten();

        targets.filter_map(|target| target.stored()).collect()
    }
}

struct Finder<'a> {
    document: &'a Document,
    by_key: HashMap<&'a str, &'a Record>,
    by_id: HashMap<Uuid, &'a Record>,
}

impl<'a> Finder<'a> {
    fn new(document: &'a Document, records: &'a [Record]) -> Self {
        let with_key = records
            .iter()
            .filter_map(|record| Some((record.key.as_deref()?, record)));

        Self {
            document,
            by_key: with_key.collect(),
            by_id: records.iter().map(|record| (record.id, record)).collect(),
        }
    }

    fn find(&self, item: &Head) -> Result<Option<&'a Record>, Problem> {
        let conflict = |message| Err(item.problem("adopt_id", Some("adopt_conflict"), message));
        let with_key = self.by_key.get(item.key.as_str()).copied();
        let stored = match item.adopt_id {
            None => with_key,
            Some(id) => {
                let Some(adopted) = self.by_id.get(&id).copied() else {
                    return conflict("Nothing has this id.");
                };

                if with_key.is_some_and(|with_key| with_key.id != id) {
                    return conflict("Another record has the key of this item already.");
                }

                Some(adopted)
            }
        };
        let Some(stored) = stored else {
            return Ok(None);
        };

        let keeper = stored.managed_by.as_ref();
        let is_allowed = match (keeper, self.document.options.adopt) {
            (Some(keeper), _) if *keeper == self.document.managed_by => true,
            (None, Adopt::Unmanaged) | (_, Adopt::Any) => true,
            _ => false,
        };

        match is_allowed {
            true => Ok(Some(stored)),
            false => Err(item.problem("key", Some("owned_by_other"), owned_by(keeper))),
        }
    }
}

fn owned_by(keeper: Option<&ManagedBy>) -> String {
    match keeper {
        Some(keeper) => format!("This record is kept by {keeper}. Set options.adopt to \"any\" to take it over."),
        None => "This record exists and no configuration keeps it. Set options.adopt to \"unmanaged\" to take it over."
            .to_owned(),
    }
}

/// What the keys stand for: the items of the document first, and otherwise what is stored.
pub struct References {
    ids: HashMap<Kind, HashMap<String, Uuid>>,
    keys: HashMap<Uuid, String>,
}

impl References {
    pub fn new(document: &Document, snapshot: &Snapshot, targets: &Targets) -> Self {
        let about = targets.stored();
        let mut references = Self {
            ids: HashMap::new(),
            keys: HashMap::new(),
        };

        for kind in Kind::ALL {
            // One that the document gives another key is not found by its old one anymore...
            let others = snapshot
                .records(kind)
                .iter()
                .filter(|record| !about.contains(&record.id));
            let mut ids: HashMap<String, Uuid> = HashMap::new();
            ids.extend(others.filter_map(|record| Some((record.key.clone()?, record.id))));
            ids.extend(document.heads(kind).iter().zip(targets.of(kind)).map(|(head, target)| {
                // One that is in the way is told once, and not again by all that refer to it...
                (head.key.clone(), target.id().unwrap_or_else(uuid7))
            }));

            references.keys.extend(ids.iter().map(|(key, id)| (*id, key.clone())));
            references.ids.insert(kind, ids);
        }

        references
    }

    pub fn known(&self, kind: Kind, key: &str) -> Option<Uuid> {
        self.ids.get(&kind)?.get(key).copied()
    }

    /// What has this key. `of` is the item that says so, or a mistake is not told of the right one.
    pub fn find(&self, kind: Kind, reference: &Reference, of: &Head, problems: &Problems) -> Option<Uuid> {
        let id = self.known(kind, &reference.key);

        if id.is_none() {
            // One in the defaults is wrong once, not for every item...
            let is_own = reference.path.starts_with(&of.path);
            problems.add(Problem {
                path: reference.path.clone(),
                kind: is_own.then_some(of.kind.name()),
                key: is_own.then(|| of.key.clone()),
                code: None,
                message: format!("No {} has this key.", kind.called()),
            });
        }

        id
    }

    /// What a document calls the records of this kind, by id.
    pub fn names(&self, kind: Kind) -> HashMap<Uuid, String> {
        let ids = self.ids.get(&kind).into_iter().flatten();

        ids.map(|(key, id)| (*id, key.clone())).collect()
    }

    /// The key of the record, also when it only gets it now.
    pub fn key(&self, id: Uuid) -> Option<&String> {
        self.keys.get(&id)
    }
}
