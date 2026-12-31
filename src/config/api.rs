use std::num::NonZeroU32;

use laravel::config::Section;

/// How much one API key may ask of the server. Requests can come in a burst up to the whole limit,
/// after which room returns evenly over the minute.
#[derive(Debug, Clone, Section)]
pub struct Api {
    #[env("API_READS_PER_MINUTE", default = NonZeroU32::new(600).unwrap())]
    pub reads_per_minute: NonZeroU32,

    /// Lower than reads: a write locks rows, adds to the log and often sets off a check.
    #[env("API_WRITES_PER_MINUTE", default = NonZeroU32::new(300).unwrap())]
    pub writes_per_minute: NonZeroU32,
}
