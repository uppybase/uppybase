# 0009. Ping checks use unprivileged ICMP sockets

- Status: Accepted
- Date: 2026-12-02

## Context

A ping normally needs a raw socket, which on Linux means running as root or holding the `NET_RAW` capability. uppybase fetches addresses that its users type in, so it should run with as little privilege as possible.

## Decision

Ping checks open unprivileged ICMP datagram sockets. The containers run as a non-root user with every Linux capability dropped (`cap_drop: ALL`) and `no-new-privileges`. `compose.yaml` pins `net.ipv4.ping_group_range` so the user's group is allowed to open those sockets.

## Consequences

- No container holds a capability, so a flaw in a check gives an attacker less to work with.
- Ping depends on a kernel setting. Docker usually sets the range already; it is pinned because a missing range makes every ping fail, which looks like every host being down.
- An installation without Docker must set `net.ipv4.ping_group_range` itself for ping monitors to work.
- A check type that truly needs a raw socket would mean giving up `cap_drop: ALL`, and deserves an ADR of its own.

## Alternatives considered

Both were considered and rejected, so that no container needs a capability.

- **`NET_RAW` on the worker container.** Works everywhere without a sysctl, but grants the ability to craft arbitrary packets to a process that handles untrusted input.
- **Calling the `ping` binary.** Needs the binary to be setuid or capable, and parsing its output.
