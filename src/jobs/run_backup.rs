use laravel::queue::{Queueable, job};
use laravel::str::Uuid;

use crate::actions::backups;
use crate::models::Backup;

#[derive(Queueable)]
pub struct RunBackup {
    pub backup_ids: Vec<Uuid>,
}

// Twice what `pg_dump` gets, which leaves as long again for the upload...
#[job(timeout = 2.hours())]
impl RunBackup {
    async fn handle(self) -> laravel::Result<()> {
        let backups = Backup::query()
            .filter(Backup::id.is_in(&self.backup_ids))
            .order_by(Backup::destination.asc())
            .get()
            .await?;

        backups::run(backups).await?;

        Ok(())
    }

    async fn failed(self, error: &laravel::Error) -> laravel::Result<()> {
        backups::abandon(&self.backup_ids, &error.to_string()).await
    }
}
