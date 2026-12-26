use laravel::http::Streamed;
use laravel::prelude::*;
use serde_json::json;

use crate::actions::logs::Actor;
use crate::actions::moves;

pub async fn store(request: Request) -> laravel::Result<Streamed> {
    let (server_move, keys) = moves::authenticate(&request).await?;
    Actor::system().remember();
    let server_move = moves::cancel(server_move).await?;

    Ok(moves::sealed(&keys, &json!({ "status": server_move.status })))
}
