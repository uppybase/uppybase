use laravel::queue::{Queueable, job};

use crate::actions::status_pages;

/// Forgets what visitors saw of the status pages and where to find those. A configuration does that itself once it is
/// applied; this is for when it is stopped before that.
#[derive(Queueable)]
pub struct ForgetStatusPages;

#[job(tries = 3, backoff = [5.seconds(), 1.minutes()])]
impl ForgetStatusPages {
    async fn handle(self) -> laravel::Result<()> {
        status_pages::forget_everything().await
    }
}
