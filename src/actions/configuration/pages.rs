//! A status page as a document describes it.

use std::collections::{HashMap, HashSet};

use laravel::str::Uuid;
use serde_json::Value;

use super::document::Kind;
use super::fields::{Fields, Place};
use super::item::{Head, Item, Reference, label, optional_text};
use super::plan::{Comparison, Planner, Role, switching};
use super::services::ROLE_KINDS;
use crate::actions::changes::Change;
use crate::actions::identity::Identity;
use crate::actions::page_services::{Placement, RolePlacement};
use crate::actions::status_pages::{self, Names, StatusPageSettings, Stored, Wanted};
use crate::http::middleware::host_of;
use crate::models::{PageTheme, RoleKind};

pub struct PageItem {
    head: Head,
    slug: String,
    description: Option<String>,
    monitors: Vec<Reference>,
    services: Vec<ServiceOnPage>,
    custom_domain: Option<String>,
    logo_url: Option<String>,
    theme: PageTheme,
    footer_text: Option<String>,
    subscriptions_enabled: bool,
    outage_mails_enabled: bool,
    published: Option<bool>,
}

#[derive(Clone)]
struct ServiceOnPage {
    service: Reference,
    public_name: Option<String>,
    roles: Vec<RoleOnPage>,
}

#[derive(Clone)]
struct RoleOnPage {
    path: String,
    kind: RoleKind,
    name: Option<String>,
    public_name: Option<String>,
}

impl Item for PageItem {
    const KIND: Kind = Kind::StatusPage;
    const FIELDS: &'static [&'static str] = &[
        "key",
        "adopt_id",
        "name",
        "slug",
        "description",
        "monitors",
        "services",
        "custom_domain",
        "logo_url",
        "theme",
        "footer_text",
        "subscriptions_enabled",
        "outage_mails_enabled",
        "published",
    ];
    const WITHOUT_DEFAULT: &'static [&'static str] = &["key", "adopt_id", "name", "slug", "custom_domain"];

    fn read(place: &Place<'_>, fields: &Fields<'_>) -> Option<Self> {
        let head = Head::read(Self::KIND, place, fields, "name", 255);
        let slug = fields.required("slug", slug);
        let custom_domain = fields.nullable("custom_domain", domain);
        let shared = Shared::read(fields);

        Some(Self {
            head: head?,
            slug: slug?,
            description: shared.description,
            monitors: shared.monitors,
            services: shared.services,
            custom_domain,
            logo_url: shared.logo_url,
            theme: shared.theme,
            footer_text: shared.footer_text,
            subscriptions_enabled: shared.subscriptions_enabled,
            outage_mails_enabled: shared.outage_mails_enabled,
            published: shared.published,
        })
    }

    fn check_defaults(fields: &Fields<'_>) {
        Shared::read(fields);
    }

    fn head(&self) -> &Head {
        &self.head
    }
}

struct Shared {
    description: Option<String>,
    monitors: Vec<Reference>,
    services: Vec<ServiceOnPage>,
    logo_url: Option<String>,
    theme: PageTheme,
    footer_text: Option<String>,
    subscriptions_enabled: bool,
    outage_mails_enabled: bool,
    published: Option<bool>,
}

impl Shared {
    fn read(fields: &Fields<'_>) -> Self {
        let services = fields.optional("services", |place| {
            Some(place.list(200)?.iter().filter_map(ServiceOnPage::read).collect())
        });

        Self {
            description: optional_text(fields, "description", 500),
            monitors: fields
                .optional("monitors", |place| Reference::list(place, 5000))
                .unwrap_or_default(),
            services: services.unwrap_or_default(),
            logo_url: fields.nullable("logo_url", |place| place.url(&["https"])),
            theme: fields
                .optional("theme", |place| place.choice(&["auto", "light", "dark"]))
                .unwrap_or_default(),
            footer_text: optional_text(fields, "footer_text", 500),
            subscriptions_enabled: fields
                .optional("subscriptions_enabled", Place::boolean)
                .unwrap_or(false),
            outage_mails_enabled: fields.optional("outage_mails_enabled", Place::boolean).unwrap_or(false),
            published: fields.optional("published", Place::boolean),
        }
    }
}

impl ServiceOnPage {
    fn read(place: &Place<'_>) -> Option<Self> {
        let fields = place.object(&["key", "public_name", "roles"])?;
        let role = |place: Place<'_>| {
            let fields = place.object(&["kind", "name", "public_name"])?;

            Some(RoleOnPage {
                path: place.path.clone(),
                kind: fields.required("kind", |place| place.choice(ROLE_KINDS))?,
                name: label(&fields, "name", 64),
                public_name: label(&fields, "public_name", 64),
            })
        };
        let roles = fields.optional("roles", |place| {
            Some(place.list(50)?.into_iter().filter_map(role).collect())
        });

        Some(Self {
            service: fields.required("key", Reference::read)?,
            public_name: label(&fields, "public_name", 64),
            roles: roles.unwrap_or_default(),
        })
    }
}

fn slug(place: &Place<'_>) -> Option<String> {
    let slug = place.filled(63)?.to_lowercase();
    let is_part = |part: &str| !part.is_empty() && part.bytes().all(is_plain);

    match slug.split('-').all(is_part) {
        true => Some(slug),
        false => place.refuse("An address holds lowercase letters and digits, with single dashes between them."),
    }
}

fn domain(place: &Place<'_>) -> Option<String> {
    let domain = place.filled(253)?.to_lowercase();
    let is_label = |label: &str| {
        let ends = |byte: Option<&u8>| byte.is_some_and(|byte| is_plain(*byte));
        let bytes = label.as_bytes();

        bytes.len() <= 63
            && ends(bytes.first())
            && ends(bytes.last())
            && bytes.iter().all(|byte| is_plain(*byte) || *byte == b'-')
    };
    let is_name = domain
        .rsplit_once('.')
        .is_some_and(|(_, last)| last.starts_with(|first: char| first.is_ascii_lowercase()));

    if !is_name || !domain.split('.').all(is_label) {
        return place.refuse("Must be a domain name such as status.example.com, without https://, a path or a port.");
    }
    if domain == host_of(&laravel::config().app.url) {
        return place.refuse("This is the address of uppybase itself.");
    }

    Some(domain)
}

fn is_plain(byte: u8) -> bool {
    byte.is_ascii_lowercase() || byte.is_ascii_digit()
}

/// Works out what becomes of the status pages. This comes after the services, whose roles they show.
pub fn plan(planner: &mut Planner<'_>) {
    let (document, snapshot) = (planner.document, planner.snapshot);
    let targets = planner.targets.of(Kind::StatusPage).to_vec();
    let mut addresses = Addresses::of(snapshot.pages.values());

    for (item, target) in document.pages.iter().zip(targets) {
        let stored = target.stored().and_then(|id| snapshot.pages.get(&id));
        let Some(id) = target.id() else {
            continue;
        };
        addresses.check(planner, item, id);

        let had_subscriptions = stored.is_some_and(|stored| stored.page.subscriptions_enabled);
        if item.subscriptions_enabled && !had_subscriptions && !snapshot.has_mail {
            planner.problems.add(item.head.problem(
                "subscriptions_enabled",
                None,
                "Set up mail in the settings first, or nobody can confirm their address.",
            ));
        }

        let Some(settings) = settings(planner, item) else {
            continue;
        };
        let wanted = settings.wanted(stored);
        let changes = {
            let names = Names {
                record: &|id| planner.name(id),
                role: &|id| role(planner, id),
            };

            match stored {
                Some(stored) => status_pages::compare(stored, &wanted, &names),
                None => describe(&wanted, &names),
            }
        };
        let shown = wanted.services.iter().map(|placement| &placement.id);
        planner
            .uses
            .extend(wanted.monitor_ids.iter().chain(shown).map(|used| (id, *used)));
        planner.settle(
            |plan| &mut plan.pages,
            Comparison {
                head: &item.head,
                target,
                stored,
                wanted,
                changes,
                switched: stored.and_then(|stored| {
                    let page = &stored.page;

                    switching(
                        "published",
                        page.published,
                        false,
                        page.pruned_at.is_some(),
                        item.published,
                    )
                }),
                not_compared: Vec::new(),
            },
        );
    }
}

/// The kind and name of a role as it will be, or as it was when it goes.
fn role(planner: &Planner<'_>, id: Uuid) -> Option<(RoleKind, String)> {
    let planned = planner.roles_by_id.get(&id);

    planned.or_else(|| planner.snapshot.roles.get(&id)).cloned()
}

/// Where pages are found, which is one page each.
struct Addresses<'a> {
    slugs: HashMap<&'a str, &'a Stored>,
    domains: HashMap<&'a str, &'a Stored>,
    /// The same for the items that came by.
    taken: HashSet<(&'static str, &'a str)>,
}

impl<'a> Addresses<'a> {
    fn of(pages: impl Iterator<Item = &'a Stored>) -> Self {
        let mut addresses = Self {
            slugs: HashMap::new(),
            domains: HashMap::new(),
            taken: HashSet::new(),
        };

        for stored in pages {
            addresses.slugs.insert(&stored.page.slug, stored);
            if let Some(domain) = &stored.page.custom_domain {
                addresses.domains.insert(domain, stored);
            }
        }

        addresses
    }

    /// One that another page gives up in the same run counts as taken, as with the names of services.
    fn check(&mut self, planner: &mut Planner<'a>, item: &'a PageItem, id: Uuid) {
        let slug = Some(("slug", &self.slugs, item.slug.as_str()));
        let domain = item.custom_domain.as_deref();
        let domain = domain.map(|domain| ("custom_domain", &self.domains, domain));

        for (field, holders, wanted) in slug.into_iter().chain(domain) {
            if let Some(other) = holders.get(wanted).filter(|other| other.page.id != id) {
                let message = format!(
                    "The status page \"{}\" has this already. To swap it, do it in two runs.",
                    other.page.name
                );
                planner
                    .conflicts
                    .push(item.head.problem(field, Some("conflict"), message));
            }
            if !self.taken.insert((field, wanted)) {
                planner
                    .problems
                    .add(item.head.problem(field, None, "Another item has this too."));
            }
        }
    }
}

/// The settings an item asks for, or `None` when it names something that does not exist.
fn settings(planner: &Planner<'_>, item: &PageItem) -> Option<StatusPageSettings> {
    let (problems, references) = (planner.problems, &planner.references);
    let head = &item.head;
    let find = |kind, listed: Vec<&Reference>| {
        let mut ids: Vec<Uuid> = Vec::with_capacity(listed.len());
        let mut seen = HashSet::new();

        for reference in listed {
            let Some(id) = references.find(kind, reference, head, problems) else {
                continue;
            };
            if !seen.insert(id) {
                problems.add(head.problem_at(&reference.path, None, "This is listed twice."));
            }
            ids.push(id);
        }

        ids
    };

    problems.none_in(|| {
        let monitor_ids = find(Kind::Monitor, item.monitors.iter().collect());
        let service_ids = find(
            Kind::Service,
            item.services.iter().map(|shown| &shown.service).collect(),
        );
        let mut services = Vec::new();

        // They only belong together when all of them were found...
        if service_ids.len() == item.services.len() {
            for (shown, id) in item.services.iter().zip(service_ids) {
                let roles = planner.roles.get(&id).map_or(&[][..], Vec::as_slice);
                let has_roles = planner.roles.contains_key(&id);
                let placed = roles_on_page(shown, roles, |path| {
                    // Of a service that is refused itself the roles are not known...
                    if has_roles {
                        problems.add(head.problem_at(path, None, "The service has no such role."));
                    }
                });

                services.push(Placement::new(id, shown.public_name.as_deref(), placed));
            }
        }

        Some(StatusPageSettings {
            name: head.name.clone(),
            slug: item.slug.clone(),
            description: item.description.clone(),
            published: item.published,
            monitor_ids: Some(monitor_ids),
            services: Some(services),
            custom_domain: item.custom_domain.clone(),
            logo_url: item.logo_url.clone(),
            theme: Some(item.theme),
            footer_text: item.footer_text.clone(),
            subscriptions_enabled: Some(item.subscriptions_enabled),
            outage_mails_enabled: Some(item.outage_mails_enabled),
            identity: Identity {
                key: Some(Some(head.key.clone())),
                managed_by: Some(Some(planner.document.managed_by.clone())),
            },
        })
    })
}

/// The roles that a page shows, by kind and name. Of several that share those, each is meant once and in their order.
fn roles_on_page(shown: &ServiceOnPage, roles: &[Role], missing: impl Fn(&str)) -> Vec<RolePlacement> {
    let mut left: Vec<&Role> = roles.iter().collect();
    let mut placed = Vec::new();

    for role in &shown.roles {
        let name = role.name.as_deref().unwrap_or(role.kind.label());
        let found = left
            .iter()
            .position(|(_, kind, known)| *kind == role.kind && known == name);

        match found {
            Some(index) => placed.push(RolePlacement {
                id: left.remove(index).0,
                public_name: role.public_name.clone(),
            }),
            None => missing(&role.path),
        }
    }

    placed
}

/// In what a new page differs from one that says as little as it can.
fn describe(wanted: &Wanted, names: &Names<'_>) -> Vec<Change> {
    let mut changes = vec![
        Change::new("name", Value::Null, &wanted.name),
        Change::new("slug", Value::Null, &wanted.slug),
    ];
    let texts = [
        ("description", &wanted.description),
        ("custom_domain", &wanted.custom_domain),
        ("logo_url", &wanted.logo_url),
        ("footer_text", &wanted.footer_text),
    ];
    let said = texts.into_iter().filter(|(_, text)| text.is_some());
    changes.extend(said.map(|(field, text)| Change::new(field, Value::Null, text)));

    if wanted.theme != PageTheme::default() {
        changes.push(Change::new("theme", Value::Null, wanted.theme));
    }
    let flags = [
        ("subscriptions_enabled", wanted.subscriptions_enabled),
        ("outage_mails_enabled", wanted.outage_mails_enabled),
        ("published", wanted.published),
    ];
    let on = flags.into_iter().filter(|(_, is_on)| *is_on);
    changes.extend(on.map(|(field, is_on)| Change::new(field, Value::Null, is_on)));

    if !wanted.monitor_ids.is_empty() {
        changes.push(Change::new(
            "monitors",
            Value::Null,
            names.monitors(&wanted.monitor_ids),
        ));
    }
    if !wanted.services.is_empty() {
        changes.push(Change::new("services", Value::Null, names.services(&wanted.services)));
    }

    changes
}
