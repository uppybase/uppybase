use laravel::model::{BelongsTo, Faker, IntoCreate, create, factory, model};
use laravel::str::Uuid;
use laravel::time::Timestamp;

use crate::models::Monitor;

#[model]
pub struct CheckResult {
    pub id: Uuid,
    pub monitor_id: Uuid,
    pub up: bool,
    pub response_time_ms: Option<i32>,
    pub message: Option<String>,
    /// What a failed HTTP check got back: the status line and the start of the body. For a push monitor, the end of
    /// what its job printed, which only admins get to see; see `without_output`.
    pub response: Option<String>,
    /// The HTTP status the check got back, whether or not the monitor accepts it.
    pub status_code: Option<i32>,
    /// How long looking the host up, connecting to it and the TLS handshake took for an HTTP check. They are
    /// measured on a connection of their own, so they come on top of `response_time_ms` rather than out of it.
    pub dns_ms: Option<i32>,
    pub connect_ms: Option<i32>,
    pub tls_ms: Option<i32>,
    /// How long the job behind a push monitor took.
    pub run_ms: Option<i64>,
    /// Passed, but slower than the monitor's threshold at the time.
    #[default]
    pub degraded: bool,
    pub checked_at: Timestamp,

    #[belongs_to]
    pub monitor: BelongsTo<Monitor>,
}

impl CheckResult {
    /// The result for someone who may not read what a job printed, which can hold secrets. What an HTTP check got back
    /// came with a status. The monitor itself does not tell the two apart, as it may have been a push monitor before.
    pub fn without_output(mut self) -> Self {
        if self.status_code.is_none() {
            self.response = None;
        }

        self
    }
}

#[factory(CheckResult)]
pub struct CheckResultFactory;

impl CheckResultFactory {
    fn definition(_fake: &mut Faker) -> impl IntoCreate<CheckResult> {
        create!(CheckResult {
            monitor: Monitor::factory(),
            up: true,
            response_time_ms: 120,
            checked_at: laravel::now(),
        })
    }
}
