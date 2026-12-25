use std::net::IpAddr;

use hickory_resolver::Resolver;
use laravel::prelude::*;
use laravel::task;
use tokio::net::lookup_host;

use crate::config::monitoring::Monitoring;
use crate::http::middleware::host_of;
use crate::models::Probe;

/// The host a probe looks up, when DNS says that name does not exist.
///
/// Only that answer counts. A lookup that times out or fails some other way says nothing about the
/// name, and a monitor for a host that is merely unreachable right now must still be saved.
pub async fn unknown(probe: &Probe) -> Option<String> {
    if !laravel::config().section::<Monitoring>().verify_hosts {
        return None;
    }

    let host = looked_up(probe)?;

    does_not_exist(&host).await.then_some(host)
}

fn looked_up(probe: &Probe) -> Option<String> {
    let host = match probe {
        Probe::Http(http) => host_of(&http.url),
        Probe::Tcp { host, .. } | Probe::Certificate { host, .. } | Probe::Ping { host } => host.trim().to_string(),
        Probe::Dns { hostname, .. } => hostname.trim().to_string(),
        // A domain's registration is read from its registry, which also answers for names without DNS.
        Probe::Domain { .. } | Probe::Push(_) => return None,
    };

    let is_address = host.trim_matches(['[', ']']).parse::<IpAddr>().is_ok();

    (!host.is_empty() && !is_address).then_some(host)
}

async fn does_not_exist(host: &str) -> bool {
    // The checks resolve names this way, so a name it finds, such as one in /etc/hosts, is fine.
    if let Ok(Ok(mut addresses)) = task::timeout(2.seconds(), lookup_host((host, 0))).await
        && addresses.next().is_some()
    {
        return false;
    }

    let Ok(resolver) = Resolver::builder_tokio().and_then(|builder| builder.build()) else {
        return false;
    };

    matches!(
        task::timeout(3.seconds(), resolver.lookup_ip(host)).await,
        Ok(Err(error)) if error.is_nx_domain()
    )
}
