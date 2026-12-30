use laravel::config::server::Server;
use laravel::config::{self, Env};
use laravel::prelude::*;

use crate::actions::alert_worker;

#[config::section]
fn server(env: &Env) -> Server {
    let mut server = Server::from_env(env);

    // A worker waits this long for its worker for alerts, and an alert cut off halfway may be sent twice. The web server
    // takes no longer to stop because of it than its requests need.
    if env.get::<String>("SERVER_SHUTDOWN_TIMEOUT").is_none() {
        server.shutdown_timeout = (alert_worker::STOP_SECONDS + 5).seconds().into();
    }

    server
}
