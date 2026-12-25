use laravel::prelude::*;
use serde_json::Value;

use crate::actions::heartbeats::{Report, Signal};
use crate::http::handlers::heartbeats;

pub async fn store(Params(token): Params<String>, request: Request) -> laravel::Result<Json<Value>> {
    heartbeats::receive(&token, Report::of(Signal::Started), &request).await
}
