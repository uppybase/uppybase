use laravel::inertia;
use laravel::prelude::*;

use crate::actions::monitor_transfer;
use crate::http::handlers::monitor_imports::ImportFile;

/// Says what importing the file would do, so nothing is created before the person has seen it.
pub async fn store(Valid(file): Valid<ImportFile>) -> laravel::Result<Redirect> {
    inertia::flash("importPreview", monitor_transfer::review(file.entries()).await?)?;

    Ok(Redirect::back())
}
