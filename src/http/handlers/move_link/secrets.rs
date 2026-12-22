use laravel::http::Streamed;
use laravel::prelude::*;

use crate::actions::moves;

pub async fn store(request: Request) -> laravel::Result<Streamed> {
    let (_, keys) = moves::authenticate(&request).await?;

    Ok(moves::sealed(&keys, &moves::secrets().await?))
}
