use laravel::prelude::*;
use serde_json::Value;

use crate::actions::heartbeats::Report;
use crate::http::handlers::heartbeats;

/// How a script ended, as the shell's `$?` tells it: zero is a success, anything else a failure.
pub async fn store(Params((token, code)): Params<(String, u8)>, request: Request) -> laravel::Result<Json<Value>> {
    heartbeats::receive(&token, Report::exited(code), &request).await
}
