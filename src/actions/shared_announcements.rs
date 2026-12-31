//! One announcement on many status pages. Each page gets a copy of its own that can go its own way; what is changed for
//! all of them together leaves such a page alone, unless someone says otherwise.

use std::collections::{HashMap, HashSet};

use laravel::cache;
use laravel::db::{self, values};
use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use laravel::validation::invalid;
use serde::Serialize;

use crate::actions::{coverage, identity, page_mails};
use crate::models::{Announcement, AnnouncementLevel, Selector, SharedAnnouncement, StatusPage};

/// How a person says which pages to post on.
pub enum Pages {
    Chosen(Vec<Uuid>),
    Published,
    /// The pages that show a monitor these labels match, by itself or as part of a service.
    Showing(Selector),
}

/// The pages someone looked at before posting. Ones that nobody can visit yet are told apart.
#[laravel::input]
pub struct Shown {
    #[validate(max_items(50000))]
    pages: Vec<Uuid>,
    #[validate(max_items(50000))]
    unpublished: Vec<Uuid>,
}

/// An announcement as it was when someone looked at it.
#[laravel::input]
pub struct Seen {
    id: Uuid,
    updated_at: Timestamp,
}

pub struct Text {
    pub title: String,
    pub body: Option<String>,
    pub level: AnnouncementLevel,
}

#[derive(Debug, Serialize)]
pub struct Preview {
    pub pages: Vec<Named>,
    pub unpublished: Vec<Named>,
    /// How many emails go out when subscribers are told.
    pub emails: i64,
    /// How many people those are for. Someone who follows several of the pages gets several.
    pub people: i64,
}

#[derive(Debug, Serialize)]
pub struct Named {
    pub id: Uuid,
    pub name: String,
}

/// What came of a change to every page together.
#[derive(Default)]
pub struct Outcome {
    pub pages: usize,
    /// Pages that say something of their own, and still do.
    pub left_alone: usize,
    pub emails: i64,
}

impl Pages {
    /// The pages by name, and whether each is published.
    async fn find(&self) -> laravel::Result<Vec<StatusPage>> {
        let pages = StatusPage::query();
        let pages = match self {
            Pages::Published => pages.filter(StatusPage::published.eq(true)),
            Pages::Chosen(ids) => pages.filter(StatusPage::id.is_in(ids)),
            Pages::Showing(selector) => {
                let monitor_ids: Vec<Uuid> = coverage::matching(selector).await?.into_iter().collect();

                pages.filter(StatusPage::id.is_in(showing(&monitor_ids).await?))
            }
        };

        pages
            .order_by(StatusPage::name.asc())
            .order_by(StatusPage::id.asc())
            .get()
            .await
    }

    pub async fn preview(&self) -> laravel::Result<Preview> {
        let (published, unpublished): (Vec<StatusPage>, Vec<StatusPage>) =
            self.find().await?.into_iter().partition(|page| page.published);
        let readers = page_mails::readers(&ids(&published)).await?;
        let listening: Vec<Uuid> = readers.keys().copied().collect();
        let named = |pages: Vec<StatusPage>| {
            pages
                .into_iter()
                .map(|page| Named {
                    id: page.id,
                    name: page.name,
                })
                .collect()
        };
        let people = if listening.is_empty() {
            None
        } else {
            db::query!(
                "SELECT count(DISTINCT email) FROM page_subscribers
                 WHERE status_page_id IN ({...listening}) AND confirmed_at IS NOT NULL"
            )
            .scalar::<i64>()
            .await?
        };

        Ok(Preview {
            pages: named(published),
            unpublished: named(unpublished),
            emails: readers.values().sum(),
            people: people.unwrap_or_default(),
        })
    }

    /// The pages, which nobody else can change until this transaction ends. Whoever posts agreed to the pages they saw,
    /// so when it are others by now nothing happens.
    async fn hold(&self, shown: &Shown) -> laravel::Result<Vec<StatusPage>> {
        identity::hold_all::<StatusPage>(&ids(&self.find().await?)).await?;
        let pages = self.find().await?;

        let now: HashSet<(Uuid, bool)> = pages.iter().map(|page| (page.id, page.published)).collect();
        let seen: HashSet<(Uuid, bool)> = shown
            .pages
            .iter()
            .map(|id| (*id, true))
            .chain(shown.unpublished.iter().map(|id| (*id, false)))
            .collect();

        if now != seen {
            invalid!("pages" => "Nothing was posted. These are other pages by now, or one was published or taken offline. Look them over and try again.");
        }

        if pages.is_empty() {
            invalid!("pages" => "Choose at least one status page.");
        }

        Ok(pages)
    }
}

/// The pages that show one of these monitors, by itself or as part of a service.
pub async fn showing(monitor_ids: &[Uuid]) -> laravel::Result<Vec<Uuid>> {
    if monitor_ids.is_empty() {
        return Ok(Vec::new());
    }

    db::query!(
        "WITH meant AS (SELECT id FROM monitors WHERE id IN ({...monitor_ids}))
         SELECT status_page_id FROM monitor_status_page WHERE monitor_id IN (SELECT id FROM meant)
         UNION
         SELECT page_services.status_page_id FROM page_services
         JOIN service_roles ON service_roles.service_id = page_services.service_id
         JOIN service_role_members ON service_role_members.service_role_id = service_roles.id
         WHERE service_role_members.monitor_id IN (SELECT id FROM meant)"
    )
    .select_as::<Uuid>()
    .await
}

pub async fn create(
    text: Text,
    pages: &Pages,
    shown: &Shown,
    notify_subscribers: bool,
) -> laravel::Result<(SharedAnnouncement, Outcome)> {
    let (shared, pages, emails) = db::transaction(async |_| {
        let pages = pages.hold(shown).await?;
        let shared = create!(SharedAnnouncement {
            title: text.title.clone(),
            body: text.body.clone(),
            level: text.level,
            pages: i32::try_from(pages.len())?,
        })
        .await?;
        let rows: Vec<_> = pages.iter().map(|page| copy(&shared, page.id)).collect();
        for rows in rows.chunks(1_000) {
            db::table("announcements").insert(rows.to_vec()).await?;
        }
        let emails = match notify_subscribers {
            true => page_mails::record_all(&shared.announcements().get().await?).await?,
            false => 0,
        };

        Ok((shared, pages, emails))
    })
    .await?;

    show_changes(&pages, emails).await?;
    let outcome = Outcome {
        pages: pages.len(),
        left_alone: 0,
        emails,
    };

    Ok((shared, outcome))
}

/// Changes what the pages say. A page with a text of its own keeps it, except those in `overwrite`: the announcements
/// someone saw and chose to replace. When one of those says something else by now, nothing happens. Whether it is resolved is up to each page and does not change.
pub async fn update(
    shared: &SharedAnnouncement,
    text: Text,
    overwrite: &[Seen],
    notify_subscribers: bool,
) -> laravel::Result<(SharedAnnouncement, Outcome)> {
    let (shared, changed, left_alone, emails) = db::transaction(async |_| {
        let (mut shared, announcements) = hold(shared).await?;
        let seen: HashMap<Uuid, Timestamp> = overwrite.iter().map(|seen| (seen.id, seen.updated_at)).collect();
        let (mut changed, own): (Vec<Announcement>, Vec<Announcement>) =
            announcements.into_iter().partition(|it| it.says_the_same_as(&shared));
        let (replaced, others): (Vec<Announcement>, Vec<Announcement>) =
            own.into_iter().partition(|it| seen.contains_key(&it.id));

        if replaced.iter().any(|it| seen.get(&it.id) != Some(&it.updated_at)) {
            invalid!("overwrite" => "Nothing was changed. A page with its own text was changed in the meantime. Look at what it says now and try again.");
        }

        changed.extend(replaced);
        let changed: Vec<Uuid> = changed.iter().map(|announcement| announcement.id).collect();

        update!(Announcement::query().filter(Announcement::id.is_in(&changed)) {
            title: text.title.clone(),
            body: text.body.clone(),
            level: text.level,
        })
        .await?;
        update!(shared {
            title: text.title.clone(),
            body: text.body.clone(),
            level: text.level,
        })
        .await?;
        let changed = Announcement::query()
            .filter(Announcement::id.is_in(&changed))
            .get()
            .await?;
        let emails = match notify_subscribers {
            true => page_mails::record_all(&changed).await?,
            false => 0,
        };

        Ok((shared, changed, others.len(), emails))
    })
    .await?;

    show_changes(&pages_of(&changed).await?, emails).await?;
    let outcome = Outcome {
        pages: changed.len(),
        left_alone,
        emails,
    };

    Ok((shared, outcome))
}

/// Takes it off every page that still has it, whatever that page says.
pub async fn resolve(shared: &SharedAnnouncement) -> laravel::Result<Outcome> {
    change_resolution(shared, |resolved_at| {
        // Resolving again keeps the moment it was first resolved, as on a single page.
        (None, resolved_at.or_else(|| Some(laravel::now().timestamp())))
    })
    .await
}

/// Puts it back on the pages it was resolved on together. A page that was earlier stays as it was.
pub async fn reopen(shared: &SharedAnnouncement) -> laravel::Result<Outcome> {
    change_resolution(shared, |resolved_at| (resolved_at, None)).await
}

/// Gives the pages that are resolved at the first of these moments the second.
async fn change_resolution(
    shared: &SharedAnnouncement,
    moments: impl Fn(Option<Timestamp>) -> (Option<Timestamp>, Option<Timestamp>),
) -> laravel::Result<Outcome> {
    let changed = db::transaction(async |_| {
        let (mut shared, mut announcements) = hold(shared).await?;
        let (from, to) = moments(shared.resolved_at);
        announcements.retain(|announcement| announcement.resolved_at == from && from != to);
        let ids: Vec<Uuid> = announcements.iter().map(|announcement| announcement.id).collect();

        update!(Announcement::query().filter(Announcement::id.is_in(ids)) { resolved_at: to }).await?;
        update!(shared { resolved_at: to }).await?;

        Ok(announcements)
    })
    .await?;

    show_changes(&pages_of(&changed).await?, 0).await?;

    Ok(Outcome {
        pages: changed.len(),
        ..Outcome::default()
    })
}

/// Removes it from every page, whatever that page says.
pub async fn delete(shared: &SharedAnnouncement) -> laravel::Result<Outcome> {
    let deleted = db::transaction(async |_| {
        let (shared, announcements) = hold(shared).await?;
        shared.announcements().delete().await?;
        shared.delete().await?;

        Ok(announcements)
    })
    .await?;

    show_changes(&pages_of(&deleted).await?, 0).await?;

    Ok(Outcome {
        pages: deleted.len(),
        ..Outcome::default()
    })
}

/// It and its announcements as they are now, which nobody else can change until this transaction ends.
async fn hold(shared: &SharedAnnouncement) -> laravel::Result<(SharedAnnouncement, Vec<Announcement>)> {
    identity::hold_all::<SharedAnnouncement>(&[shared.id]).await?;
    let shared = SharedAnnouncement::find_or_fail(shared.id).await?;
    let held: Vec<Uuid> = shared.announcements().get().await?.iter().map(|it| it.id).collect();
    identity::hold_all::<Announcement>(&held).await?;
    let announcements = shared.announcements().get().await?;

    Ok((shared, announcements))
}

/// The row for one page. Visitors can see when something was posted, so no two pages get the very same moment: that
/// would tell that they got it together.
fn copy(shared: &SharedAnnouncement, page_id: Uuid) -> db::Values {
    let id = laravel::str::uuid7();
    let earlier = i64::try_from(id.as_u128() % 1_000_000).unwrap_or_default();
    let posted_at = laravel::now().minus(earlier.microseconds()).timestamp();

    values! {
        id: id,
        status_page_id: page_id,
        shared_announcement_id: shared.id,
        title: shared.title.clone(),
        body: shared.body.clone(),
        level: shared.level,
        created_at: posted_at,
        updated_at: posted_at,
    }
}

/// Lets the next visitor of each page read it anew, and sends the first of the emails.
async fn show_changes(pages: &[StatusPage], emails: i64) -> laravel::Result<()> {
    for page in pages {
        cache::forget(&page.cache_key()).await?;
    }

    if emails > 0 {
        page_mails::send_recorded().await;
    }

    Ok(())
}

async fn pages_of(announcements: &[Announcement]) -> laravel::Result<Vec<StatusPage>> {
    StatusPage::find_many(announcements.iter().map(|it| it.status_page_id).collect::<Vec<_>>()).await
}

fn ids(pages: &[StatusPage]) -> Vec<Uuid> {
    pages.iter().map(|page| page.id).collect()
}

/// How the pages of one stand.
#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct Tally {
    /// Pages that have it, resolved or not.
    pub pages: usize,
    pub open: usize,
    pub own_text: usize,
}

pub async fn tallies(all: &[SharedAnnouncement]) -> laravel::Result<HashMap<Uuid, Tally>> {
    let by_id: HashMap<Uuid, &SharedAnnouncement> = all.iter().map(|shared| (shared.id, shared)).collect();
    let mut tallies: HashMap<Uuid, Tally> = HashMap::new();
    let announcements = Announcement::query()
        .filter(Announcement::shared_announcement_id.is_in(by_id.keys().copied().collect::<Vec<_>>()))
        .get()
        .await?;

    for announcement in announcements {
        let Some(shared) = announcement.shared_announcement_id.and_then(|id| by_id.get(&id)) else {
            continue;
        };
        let tally = tallies.entry(shared.id).or_default();

        tally.pages += 1;
        tally.open += usize::from(announcement.resolved_at.is_none());
        tally.own_text += usize::from(!announcement.says_the_same_as(shared));
    }

    Ok(tallies)
}
