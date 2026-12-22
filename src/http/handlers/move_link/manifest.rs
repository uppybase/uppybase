use laravel::http::Streamed;
use laravel::prelude::*;

use crate::actions::moves;

pub async fn store(request: Request) -> laravel::Result<Streamed> {
    let (server_move, keys) = moves::authenticate(&request).await?;
    let manifest = moves::manifest(server_move, &request).await?;

    Ok(moves::sealed(&keys, &manifest))
}
