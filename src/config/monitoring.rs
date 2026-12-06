use laravel::config::Section;

#[derive(Debug, Clone, Section)]
pub struct Monitoring {
    /// Whether saving a monitor in the dashboard looks its host up, to catch a mistyped address.
    #[env("VERIFY_MONITOR_HOSTS", default = true)]
    pub verify_hosts: bool,

    /// Whether an HTTP check also opens a connection of its own to time DNS, TCP and TLS and to read
    /// the certificate's expiry.
    #[env("MEASURE_CONNECTIONS", default = true)]
    pub measure_connections: bool,
}
