use laravel::head::{self, Feed, Head};
use laravel::inertia::{self, Page, props};

use crate::actions::{page_subscribers, status_pages};
use crate::models::StatusPage;

pub async fn show(status_page: StatusPage) -> laravel::Result<Page> {
    if !status_page.published {
        return Err(laravel::abort(404));
    }

    let status = status_pages::public_status(&status_page).await?;

    head::merge(Head::new().feed(Feed::rss(format!("{}/feed.xml", status_page.address())).title(&status_page.name)));

    Ok(inertia::render(
        "status/Show",
        props! {
            page => serde_json::json!({
                "name": status_page.name,
                "description": status_page.description,
                "logo_url": status_page.logo_url,
                "theme": status_page.theme,
                "footer_text": status_page.footer_text,
                "can_subscribe": page_subscribers::are_welcome(&status_page).await?,
            }),
            status,
        },
    ))
}
