use laravel::config::Section;

#[derive(Debug, Clone, Section)]
pub struct Workers {
    /// How many jobs about alerts run side by side, apart from what `queue:work --concurrency` gives the checks.
    #[env("ALERT_WORKER_CONCURRENCY", default = 4)]
    pub alert_concurrency: u16,
}
