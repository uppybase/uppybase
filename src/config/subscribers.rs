use laravel::config::Section;

/// Email to the subscribers of status pages.
#[derive(Debug, Clone, Section)]
pub struct Subscribers {
    /// How many emails leave per minute, over all pages together. Many mail providers refuse more than their limit.
    #[env("SUBSCRIBER_MAILS_PER_MINUTE", default = 60)]
    pub mails_per_minute: i64,
}
