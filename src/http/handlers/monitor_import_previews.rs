use laravel::inertia;
use laravel::prelude::*;

use crate::actions::monitor_transfer;
use crate::http::handlers::monitor_imports::ImportFile;

/// Says what importing the file would do, so nothing is created before the person has seen it.
pub async fn store(Valid(mut file): Valid<ImportFile>) -> laravel::Result<Redirect> {
    let services = file.services.take().unwrap_or_default();
    let monitors = monitor_transfer::review(file.entries()).await?;
    let services = monitor_transfer::review_services(services, &monitors).await?;

    inertia::flash("importPreview", monitors)?;
    inertia::flash("importServicesPreview", services)?;

    Ok(Redirect::back())
}
