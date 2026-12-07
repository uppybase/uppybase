use laravel::prelude::*;

use crate::actions::backups;
use crate::actions::logs::{self, Event};
use crate::models::{Backup, BackupDestination, BackupStatus};

pub async fn show(backup: Backup) -> laravel::Result<Response> {
    if backup.status != BackupStatus::Completed {
        return Err(laravel::abort(404));
    }

    let Some(disk) = backups::disk(backup.destination).await? else {
        return Err(laravel::abort(404));
    };

    logs::record(Event::BackupDownloaded)
        .with("file", backup.file_name())
        .await?;

    let response = match backup.destination {
        BackupDestination::Local => disk.download(&backup.path)?.name(backup.file_name()).into_response(),
        // The browser fetches the dump from the bucket itself, so it never passes through the app...
        BackupDestination::S3 => Redirect::to(disk.temporary_url(&backup.path, 5.minutes()).await?).into_response(),
    };

    Ok(response)
}
