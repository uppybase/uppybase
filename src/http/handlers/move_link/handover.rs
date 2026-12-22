use laravel::http::Streamed;
use laravel::prelude::*;

use crate::actions::moves;

/// Stops this server and answers with its last dump.
pub async fn store(request: Request) -> laravel::Result<Streamed> {
    let (server_move, keys) = moves::authenticate(&request).await?;
    moves::hand_over(server_move).await?;

    moves::sealed_dump(keys).await
}
