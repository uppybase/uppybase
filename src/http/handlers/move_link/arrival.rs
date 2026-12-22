use laravel::http::Streamed;
use laravel::prelude::*;

use crate::actions::relay::Peer;
use crate::actions::{moves, relay};

/// Says which of the two servers of a move answers here, to whoever holds the pairing code.
pub async fn store(request: Request) -> laravel::Result<Streamed> {
    let keys = relay::authenticate(&request, Peer::Paired).await?;

    Ok(moves::sealed(&keys, &relay::introduce().await?))
}
