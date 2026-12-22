use laravel::prelude::*;

use crate::actions::relay;
use crate::http::handlers::server_moves;
use crate::http::toast;

/// Closes a move that is done, on whichever of its two servers this is.
pub async fn store() -> laravel::Result<Redirect> {
    if !relay::close().await? {
        laravel::abort!(404);
    }

    toast::success("move_closed", "")?;

    Ok(redirect!(server_moves::show))
}
