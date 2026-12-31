//! How uppy ends.

use crate::api::Fault;

pub const FINE: i32 = 0;
pub const ERROR: i32 = 1;
pub const CHANGES: i32 = 2;
pub const CONFLICT: i32 = 3;
pub const UNREACHABLE: i32 = 4;
/// Uppy itself failed in `maintenance run`, where every other code belongs to the command.
pub const RUN_FAILED: i32 = 125;
pub const NOT_EXECUTABLE: i32 = 126;
pub const NOT_FOUND: i32 = 127;

/// The exit code, or why there is none better than an error.
pub type Outcome = Result<i32, Failure>;

#[derive(Debug)]
pub struct Failure {
    pub code: i32,
    pub message: String,
}

impl Failure {
    pub fn new(code: i32, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl From<String> for Failure {
    fn from(message: String) -> Self {
        Self::new(ERROR, message)
    }
}

impl From<&str> for Failure {
    fn from(message: &str) -> Self {
        Self::new(ERROR, message)
    }
}

impl From<Fault> for Failure {
    fn from(fault: Fault) -> Self {
        Self::new(fault.exit_code(), fault.to_string())
    }
}
