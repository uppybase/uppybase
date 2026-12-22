use laravel::http::Streamed;
use laravel::prelude::*;
use serde::Deserialize;
use serde_json::json;

use crate::actions::{moves, relay};

#[derive(Deserialize, Default)]
struct Reach {
    address: String,
}

/// Tries the address the other server wants things passed on to, before this one hands over.
pub async fn store(request: Request) -> laravel::Result<Streamed> {
    let (_, keys) = moves::authenticate(&request).await?;
    let reach: Reach = request
        .content()
        .and_then(|body| serde_json::from_slice(body).ok())
        .unwrap_or_default();

    Ok(moves::sealed(
        &keys,
        &json!({ "reached": relay::reaches(&keys, &reach.address).await }),
    ))
}
