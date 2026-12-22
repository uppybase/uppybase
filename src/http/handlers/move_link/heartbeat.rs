use laravel::http::Streamed;
use laravel::prelude::*;

use crate::actions::relay::Peer;
use crate::actions::{moves, relay};

/// Takes a heartbeat that reached the server this one took over from.
pub async fn store(request: Request) -> laravel::Result<Streamed> {
    let keys = relay::authenticate(&request, Peer::Left).await?;
    let answer = relay::receive_heartbeat(&keys, &request).await?;

    Ok(moves::sealed(&keys, &answer))
}
