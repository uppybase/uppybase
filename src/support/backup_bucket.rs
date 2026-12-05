use laravel::config::filesystems::S3Disk;
use laravel::container::singleton;
use laravel::storage::{self, Disk};

use crate::models::S3Config;

/// Opens the bucket backups are uploaded to. It is a service so tests can swap in a disk that never leaves the machine.
#[derive(Default)]
pub struct BackupBucket {
    fake: Option<Disk>,
}

impl BackupBucket {
    pub fn fake(disk: Disk) -> Self {
        Self { fake: Some(disk) }
    }

    pub fn open(&self, config: &S3Config) -> laravel::Result<Disk> {
        if let Some(disk) = &self.fake {
            return Ok(disk.clone());
        }

        let mut disk =
            S3Disk::new(&config.bucket, &config.region).credentials(&config.access_key_id, &config.secret_access_key);

        if let Some(endpoint) = &config.endpoint {
            disk = disk.endpoint(endpoint);
        }

        if config.path_style {
            disk = disk.path_style();
        }

        storage::build(disk)
    }
}

#[singleton]
async fn backup_bucket() -> laravel::Result<BackupBucket> {
    Ok(BackupBucket::default())
}
