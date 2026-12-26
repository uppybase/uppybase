use laravel::http::Streamed;
use laravel::prelude::*;
use serde::Deserialize;
use serde_json::json;

use crate::actions::moves;

#[derive(Deserialize, Default)]
struct Completion {
    address: Option<String>,
}

pub async fn store(request: Request) -> laravel::Result<Streamed> {
    let (server_move, keys) = moves::authenticate(&request).await?;
    let completion: Completion = request
        .content()
        .and_then(|body| serde_json::from_slice(body).ok())
        .unwrap_or_default();
    let server_move = moves::complete(server_move, completion.address).await?;

    Ok(moves::sealed(&keys, &json!({ "status": server_move.status })))
}
