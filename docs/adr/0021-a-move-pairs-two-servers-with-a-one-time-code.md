# 0021. A move pairs two servers with a one-time code

- Status: Accepted
- Date: 2026-12-22

## Context

Moving by hand ([0020](0020-an-installation-is-active-on-standby-or-retired.md)) means carrying a dump and the `.env` between servers and running commands on both in the right order. Letting the new server fetch everything itself is simpler and leaves less to get wrong, but it opens a door that was shut: a route that hands out the whole database, and with it the question of `APP_KEY`. Everything stored encrypted (probe settings, channel credentials, mail and backup settings, two-factor secrets) is sealed with that key, so the new server needs either the key or the secrets in another form. Until now `APP_KEY` never left the server through the application.

## Decision

An admin of the active server prepares a move under **Settings > Move server**, confirming with their password. That makes a **pairing code**: 32 random bytes, shown once, valid for an hour until a server uses it and for seven days after. Whoever holds the code can copy the installation; nothing else can.

- **The code is the only secret both sides share.** Every request of the new server is signed with a key derived from it (HMAC-SHA256 over method, path, time, a nonce and the body), and every answer is sealed with another derived key (XChaCha20-Poly1305, in frames, so a dump streams). TLS is still expected, but a proxy that ends it, or a move over plain HTTP inside a network, sees no key, no dump and no code.
- **The routes live under `/api/move` and answer 404 to anything unsigned**, so they say nothing about whether a move is open. A request is refused when its time is more than a minute off or its nonce was seen. Three wrong signatures while the code waits for its first use revoke it; after a server has connected, wrong signatures are only refused, so a stranger cannot call off a move that is under way.
- **There are two ways in, and they differ in what crosses.**
  - From the terminal (`install.sh --move-from`), before the new server has an `.env`: it asks for `APP_KEY` and the settings that belong to the installation, and writes them down. Both servers then share the key, as after a move by hand.
  - From the browser (`/setup`, only while the installation has no user): the new server already has its own `APP_KEY` and keeps it. It asks for the stored secrets instead, which the old server decrypts and sends inside the sealed answer, and the new server seals them again with its own key after the restore. `APP_KEY` does not cross.
- **One open move at a time**, started only on an active server. Every step is logged with the address that asked: the connection, the key or the secrets being sent, the handover, the completion.
- **Both servers run the same version.** The copy is a `pg_dump` ([0006](0006-postgres-holds-everything-backups-are-pg-dump.md)) restored as it is, with no migration after it; a move is not also an upgrade.
- **Taking over is one request.** The old server retires and streams its last dump in the same answer, so nothing is recorded there after the dump. If the new server fails after that, it tells the old one to go back to work; the old one also goes back when an admin cancels the move there.

`tests/moves.rs` holds a test that fails when an encrypted column exists that a move does not carry.

## Consequences

- A pairing code is as sensitive as a backup and the `.env` together, for as long as it is valid. The interface says so, shows it once and stores it in the open only on the server that made it, where the database holds everything already.
- After a move through the browser the two servers have different keys. A backup of the old server restores on the new one only with the old key; the recovery key of the new server is the one to keep from then on.
- A new encrypted column must be added to `moves::SECRET_COLUMNS`, or the browser route would carry it as something the new server cannot read. The test points that out.
- `APP_URL` is not carried: the new server answers only for its own `APP_URL` ([0007](0007-custom-domains-behind-the-proxy.md)) and must be reachable under another name until DNS is switched. Setting it to the old address afterwards is a step by hand.
- The copy and the takeover run inside the web process, not on the queue: the queue's tables are among the ones being replaced.
- Moving between different versions means upgrading the old server first.

## Alternatives considered

- **Keep moving by hand only.** No new route, but the order of five commands on two servers is exactly what people get wrong, and the cost of that is alerts sent twice or not at all.
- **Rely on TLS alone, with a bearer token.** Simpler, but the token and `APP_KEY` would be readable wherever TLS ends, and a move inside a private network often has no TLS.
- **Always send `APP_KEY`.** One route instead of two, but a server set up through the browser would have to replace its key and restart itself, and the key would cross in the route where it does not need to.
- **Push from the old server to the new one.** The old server would need to reach the new one and hold a credential for it; pulling needs one direction and one secret, and the new server is the one that knows when it is ready.
