use laravel::prelude::*;

use crate::actions::{page_feed, status_pages};
use crate::models::StatusPage;

pub async fn show(status_page: StatusPage) -> laravel::Result<Response> {
    if !status_page.published {
        return Err(laravel::abort(404));
    }

    let status = status_pages::public_status(&status_page).await?;

    Ok(page_feed::render(&status_page, &status)
        .with_headers([
            ("content-type", "application/rss+xml; charset=utf-8"),
            ("cache-control", "public, max-age=60"),
        ])
        .into_response())
}
