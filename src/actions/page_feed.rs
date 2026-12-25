use laravel::time::Timestamp;
use sha2::{Digest, Sha256};

use crate::actions::status_pages::PublicStatus;
use crate::models::StatusPage;

struct Item {
    title: String,
    body: Option<String>,
    at: Timestamp,
    /// What makes this item itself: a reader shows it again when this changes.
    identity: String,
}

/// The news of a status page as RSS. It is made from what the page shows and from nothing else, so it can never tell
/// a reader more than a visitor sees.
pub fn render(page: &StatusPage, status: &PublicStatus) -> String {
    let mut items = items(status);
    items.sort_by_key(|item| std::cmp::Reverse(item.at));

    let address = page.address();
    let entries: String = items.iter().map(|item| entry(page, &address, item)).collect();

    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:atom="http://www.w3.org/2005/Atom">
<channel>
<title>{title}</title>
<link>{link}</link>
<atom:link href="{link}/feed.xml" rel="self" type="application/rss+xml"/>
<description>{description}</description>
<lastBuildDate>{built}</lastBuildDate>
<ttl>5</ttl>
{entries}</channel>
</rss>
"#,
        title = escape(&page.name),
        link = escape(&address),
        description = escape(page.description.as_deref().unwrap_or(&page.name)),
        built = date(status.generated_at),
    )
}

fn items(status: &PublicStatus) -> Vec<Item> {
    let outages = status.incidents.iter().flat_map(|incident| {
        let identity = format!("{}:{}", incident.started_at, incident.name);
        let down = Item {
            title: format!("{} is down", incident.name),
            body: None,
            at: incident.started_at,
            identity: format!("down:{identity}"),
        };
        let recovered = incident.resolved_at.map(|at| Item {
            title: format!("{} works again", incident.name),
            body: Some(format!("It went down on {}.", moment(incident.started_at))),
            at,
            identity: format!("up:{identity}"),
        });

        [Some(down), recovered].into_iter().flatten()
    });
    let announcements = status.announcements.iter().map(|announcement| Item {
        title: announcement.title.clone(),
        body: announcement.body.clone(),
        at: announcement.posted_at,
        identity: format!("announcement:{}", announcement.posted_at),
    });
    let updates = status.reports.iter().flat_map(|report| {
        report.updates.iter().map(|update| Item {
            title: format!("Update about {}", report.name),
            body: Some(update.body.clone()),
            at: update.posted_at,
            identity: format!("update:{}", update.posted_at),
        })
    });

    outages.chain(announcements).chain(updates).collect()
}

fn entry(page: &StatusPage, address: &str, item: &Item) -> String {
    let guid = hex::encode(Sha256::digest(format!("{}:{}", page.id, item.identity)));
    let description = item.body.as_deref().map_or_else(String::new, |body| {
        // Readers show a description as HTML, so the text is escaped for that first and then for XML.
        let html = escape(body).replace('\n', "<br>");

        format!("<description>{}</description>\n", escape(&html))
    });

    format!(
        "<item>\n<title>{title}</title>\n{description}<link>{link}</link>\n\
         <guid isPermaLink=\"false\">{guid}</guid>\n<pubDate>{at}</pubDate>\n</item>\n",
        title = escape(&item.title),
        link = escape(address),
        at = date(item.at),
    )
}

fn date(at: Timestamp) -> String {
    at.strftime("%a, %d %b %Y %H:%M:%S +0000").to_string()
}

fn moment(at: Timestamp) -> String {
    at.strftime("%-d %b %Y, %H:%M UTC").to_string()
}

/// Control characters are left out: XML has no way to write them, and one would make the whole feed unreadable.
fn escape(text: &str) -> String {
    text.chars()
        .filter(|character| !character.is_control() || matches!(character, '\n' | '\t'))
        .filter(|character| !matches!(character, '\u{fffe}' | '\u{ffff}'))
        .map(|character| match character {
            '&' => "&amp;".to_owned(),
            '<' => "&lt;".to_owned(),
            '>' => "&gt;".to_owned(),
            '"' => "&quot;".to_owned(),
            '\'' => "&#39;".to_owned(),
            other => other.to_string(),
        })
        .collect()
}
