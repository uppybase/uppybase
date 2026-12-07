use laravel::prelude::*;

use crate::actions::logs::{self, Event};
use crate::actions::monitor_transfer;

/// Every monitor as a JSON file to keep or to import elsewhere.
pub async fn show() -> laravel::Result<Response> {
    let export = monitor_transfer::export().await?;
    logs::record(Event::MonitorsExported).await?;
    let file_name = format!("uppybase-monitors-{}.json", laravel::now().strftime("%Y-%m-%d"));

    Ok(serde_json::to_string_pretty(&export)?
        .with_headers([
            ("content-type", "application/json; charset=utf-8".to_string()),
            ("content-disposition", format!("attachment; filename=\"{file_name}\"")),
        ])
        .into_response())
}
