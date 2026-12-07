# 0007. Custom status page domains rely on the reverse proxy for TLS

- Status: Accepted
- Date: 2026-12-02

## Context

A status page should be reachable on the owner's own domain, such as `status.acme.com`. That means the app answers for hosts that are stored in the database and change at runtime, on a domain that must never expose the dashboard, the login or the API.

## Decision

- **Routing by host.** A custom domain serves its status page at `/`, plus assets and the health check, and answers 404 for everything else. `/status/<address>` on the main URL keeps working.
- **Trusted hosts from the database.** The framework's `TrustHosts` only takes a fixed list, so `serve_custom_domains` takes its place. It trusts the `APP_URL` host, its subdomains and the domains stored on status pages, and answers 400 to any other host outside the `local` environment. The domain map is cached and forgotten whenever a status page is created, updated or deleted.
- **No sessions on custom domains.** Cookies are stripped in both directions and the public status route starts no session.
- **TLS is the proxy's job.** uppybase speaks plain HTTP and issues no certificates. The reverse proxy in front of it answers for each domain and passes the original `Host` along.
- **Heartbeats skip the host check**, since the scripts that send them often reach the app on an internal address.

## Consequences

- No ACME client, certificate storage or port 443 in the app, and the containers stay unprivileged.
- Adding a custom domain takes two steps outside the app: a DNS record and a line in the proxy's configuration. With Caddy the certificate then follows by itself.
- `TRUSTED_PROXIES` must be set correctly, or the app does not know a visit used HTTPS.
- Opening the app on its IP address or another name than `APP_URL` gives a 400. The answer names the configured address and the fix, because that is the first thing many people do after installing.
- `SESSION_DOMAIN` must not be a parent domain that a custom domain shares.
- A new public route must be considered for custom domains explicitly: it is unreachable there unless allowed.

## Alternatives considered

- **Issuing certificates in the app.** Considered and rejected. One step less for the admin, but it needs ports 80 and 443, certificate storage and renewal, and duplicates what the proxy already does for the main URL.
