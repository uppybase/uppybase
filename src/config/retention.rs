use laravel::config::Section;

/// How long uptime history and the log are kept.
#[derive(Debug, Clone, Section)]
pub struct Retention {
    /// Whole UTC days of raw check results to keep before today. The monitor page's 30-day range reads raw results.
    #[env("CHECK_RESULTS_RETENTION_DAYS", default = 31)]
    pub check_results_days: i64,

    /// Whole UTC days of daily rollups to keep before today. Status pages show the last 90.
    #[env("CHECK_ROLLUPS_RETENTION_DAYS", default = 400)]
    pub rollup_days: i64,

    /// Days of log entries about checks and alerts to keep.
    #[env("LOG_RETENTION_DAYS", default = 30)]
    pub log_days: i64,

    /// Days of every other log entry to keep: sign-ins, changes to the setup, backups.
    #[env("AUDIT_LOG_RETENTION_DAYS", default = 90)]
    pub audit_log_days: i64,

    /// Days of sent mail to keep in the mail log.
    #[env("MAIL_LOG_RETENTION_DAYS", default = 30)]
    pub mail_log_days: i64,
}
