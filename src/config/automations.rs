use laravel::config::Section;

#[derive(Debug, Clone, Section)]
pub struct Automations {
    /// How many alerts one channel gets within the window before further ones are held back, so a
    /// flapping monitor or a mistaken flow cannot flood it.
    #[env("ALERTS_PER_CHANNEL", default = 20)]
    pub alerts_per_channel: i64,

    #[env("ALERTS_PER_CHANNEL_WINDOW_SECONDS", default = 600)]
    pub alert_window_seconds: i64,
}
