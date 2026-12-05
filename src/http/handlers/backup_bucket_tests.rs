use laravel::prelude::*;

use crate::actions::backups;
use crate::http::toast;

/// Tries the saved bucket, so a wrong key or bucket name shows up now rather than in tonight's backup.
pub async fn store() -> laravel::Result<Redirect> {
    match backups::test_bucket().await {
        Ok(()) => toast::success("backup_bucket_reached", "")?,
        Err(error) => toast::error("backup_bucket_failed", "", error)?,
    }

    Ok(Redirect::back())
}
