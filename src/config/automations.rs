use laravel::config::Section;

#[derive(Debug, Clone, Section)]
pub struct Automations {
    /// How many alerts one channel gets within the window before further ones are held back, so a
    /// flapping monitor or a mistaken flow cannot flood it. 0, the default, holds nothing back: until
    /// held-back alerts are summed up in one message, a large outage must not lose any.
    #[env("ALERTS_PER_CHANNEL", default = 0)]
    pub alerts_per_channel: i64,

    #[env("ALERTS_PER_CHANNEL_WINDOW_SECONDS", default = 600)]
    pub alert_window_seconds: i64,
}
