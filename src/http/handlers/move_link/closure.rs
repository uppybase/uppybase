use laravel::http::Streamed;
use laravel::prelude::*;
use serde_json::json;

use crate::actions::relay::Peer;
use crate::actions::{moves, relay};

/// Closes this server's side of a move, because the other server closed its own.
pub async fn store(request: Request) -> laravel::Result<Streamed> {
    let keys = relay::authenticate(&request, Peer::Either).await?;
    relay::close_here().await?;

    Ok(moves::sealed(&keys, &json!({ "closed": true })))
}
