# 0023. A server that was left passes on what still reaches it

- Status: Accepted
- Date: 2026-12-22

## Context

After a move ([0021](0021-a-move-pairs-two-servers-with-a-one-time-code.md)) the new server works and the old one is retired ([0020](0020-an-installation-is-active-on-standby-or-retired.md)), but DNS does not change everywhere at once. For hours, sometimes days, part of the world still reaches the old server. A script that sends its heartbeat there gets an answer and its monitor goes down on the new server: a false alarm caused by the move. A visitor who opens a status page there sees the state of the moment the old server stopped, shown as if it were now.

## Decision

Until the move is closed, the two servers keep the pairing code and the old one passes on what still reaches it:

- **Heartbeats** (`/api/push/{token}`) are sent to the new server at `/api/move/heartbeat`, signed with the pairing code and with the token sealed in the body, so it is not readable in an address when the servers talk over plain HTTP. The sender gets the new server's answer: 200, 404 for a token it does not know, and 503 when the new server could not be reached, so a heartbeat that got nowhere is seen to fail where it was sent.
- **Public status pages and their badges** are fetched from the new server as any visitor would, kept for 30 seconds and shown under the address that was asked for, custom domains included. When the new server cannot be reached the answer is 503, not the old page.
- **The REST API** answers 503 with a message that the installation moved. It cannot be passed on under the same name, and an API client must not read or change the data of a server that no longer works.
- **The interface** stays as it is, so the way back (`installation:activate`) can be found.

The new server keeps `link.json` ([0022](0022-a-server-that-copies-keeps-the-move-in-files.md)) after taking over, marked as arrived, and accepts a passed-on heartbeat only with a valid signature.

**Where things are passed on to** is an address the person moving gives at the takeover, `APP_URL` of the new server unless they say otherwise. It cannot be the name of the installation, which still points to the old server. Before the old server stops, it calls that address (`/api/move/reach`, then `/api/move/arrival` there) and the takeover only goes on when the server that waits to take over answers. Without this check, an address that leads back to the old server had it answer its own heartbeats with 200 and record them where nobody looks. For the same reason a server that was left never accepts a passed-on heartbeat, and a page request that was passed on once is not passed on again. The new server answers on the address it took over on until the move is closed, also after `APP_URL` changed to the installation's name. A person whose new server cannot be reached from the old one at all can take over without passing on.

Routes under `/api/move/` are answered on any host name, like heartbeats already were ([0007](0007-custom-domains-behind-the-proxy.md)): the servers find each other on whatever name reaches them and prove who they are by signing. That is also how the new server shows where each name of the installation points: it asks at that name who answers (`/api/move/arrival`), and only a server holding the pairing code can say.

Passing on ends when an admin closes the move on either server, which tells the other one, or by itself after 30 days. Closing removes the pairing code on both.

## Consequences

- A move no longer causes false alarms for heartbeat monitors while DNS changes, as long as the old server keeps running and can reach the new one.
- The pairing code now lives longer than the move itself: up to 30 days after the takeover, encrypted with `APP_KEY` on both servers. After the takeover it no longer opens the routes that hand out the dump, the key or the secrets; it only signs what is passed on.
- The new server needs an address of its own that the old server can reach, for as long as things are passed on. A move to a server that only the installation's name leads to passes nothing on.
- The old server must stay switched on until DNS has changed. The page of the new server shows per name who answers, and says when the old one can go.
- A page that is passed on holds the links the new server builds from its own `APP_URL`, which is why `APP_URL` is set to the old address once DNS points there.
- A third middleware runs on every request for a heartbeat, a status page or the API. On a server that is not retired it costs one read of the role.
- Anything else that is public and added later (a feed, a new badge) shows old data on a retired server unless it is added to what is passed on.

## Alternatives considered

- **Redirect to the new server.** A script that posts a heartbeat with `curl` does not follow a redirect unless told to, and the new server has no name of its own that is meant to last.
- **Accept heartbeats on the old server and sync them later.** The old server would be recording again after its last dump, which is exactly what retiring it rules out.
- **Show the frozen status page with a notice.** Simple, but a status page that cannot say what is wrong during an outage fails at the one thing it is for.
- **Switch the old server off at the takeover.** That makes the length of the gap depend on DNS, which nobody controls.
