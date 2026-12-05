use laravel::config::Section;

/// Where backups find PostgreSQL's client tools.
#[derive(Debug, Clone, Section)]
pub struct Backups {
    /// The directory holding `pg_dump` and `pg_restore`, for installations that keep them off the `PATH`.
    #[env("PG_BIN_DIR")]
    pub pg_bin_dir: Option<String>,
}
