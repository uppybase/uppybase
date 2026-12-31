use std::time::Duration;

use crate::api::{Fault, Server};
use crate::args::Connection;
use crate::console;
use crate::failure::{FINE, Outcome};

pub fn run(connection: &Connection) -> Outcome {
    console::print(concat!("uppy ", env!("CARGO_PKG_VERSION")));

    if let Some(server) = Server::without_key(connection)? {
        console::print(&format!("uppybase {} at {}", of(&server)?, server.base()));
    }

    Ok(FINE)
}

pub fn of(server: &Server) -> Result<String, Fault> {
    let answer = server.get("/version", &[], Duration::from_secs(15))?;

    match answer["uppybase"].as_str() {
        Some(version) => Ok(version.to_owned()),
        None => Err(Fault::Unexpected {
            base: server.base().to_owned(),
            status: 200,
        }),
    }
}
