# 0024. Subscribers hear only what the page shows, and of outages only when the page says so

- Status: Accepted
- Date: 2026-12-25

## Context

Visitors want to hear about trouble without looking at a status page all day. An email cannot be taken back, it reaches people outside the team, and there can be thousands of them. A page also hides a lot on purpose (0016): the names of monitors inside a service, causes, and services elsewhere that take one down.

Tools differ in who decides that visitors are told. Some email every outage, some only what a person writes.

## Decision

- **Everything sent comes from what the page shows.** The feed is made from the data of the page itself. An email names monitors and services as the page does, and never gives a cause. When it leaves, it is checked again: what was taken off the page, resolved or renamed since is not sent.
- **Each page chooses, and by default only people write to subscribers.** An announcement or a public incident update is emailed when someone ticks the box for it. Emailing outages automatically is a setting per page that is off at first.
- **Automations decide when an outage is told** (0012), with a step of its own and two default flows that wait five minutes. The page decides what is said and to whom, so the step has nothing to configure. It does not count as alerting the team: a monitor that only such a flow listens to is still reported as one nobody hears of.
- **An outage of a page is bundled.** What goes down within two minutes shares an email. Recovery is found by comparing with the page every minute, as with service incidents (0015), and told once, when everything that was mailed about has worked for five minutes.
- **Subscribing takes a confirmed address, and links only show a button.** Mail scanners open links, so opening one never confirms or unsubscribes. Signing up gives the same answer whether or not an address is known.
- **A mailing is written down with one delivery per subscriber**, and a delivery is claimed before it is sent. When a worker dies halfway, the email counts as failed: missing one is better than getting it twice.
- **Subscriber email has its own queue, `subscribers`, which a worker looks at after everything else**, and at most `SUBSCRIBER_MAILS_PER_MINUTE` leave per minute.
- **A custom domain opens exactly the paths this needs**, next to the page itself (0007). Nothing under them sets a session.

## Consequences

- Anything new that is sent to subscribers has to come from what the page shows, and needs a test with a hidden cause.
- A worker that is started without `--queue=default,subscribers` sends subscribers nothing. The page with subscribers warns once email has waited for 15 minutes.
- Addresses are stored as plain text, like those of users, so backups hold them. Unsubscribing deletes the row, and an address that is not confirmed is deleted after two days.
- With the default flows an outage is emailed after about seven to eight minutes, and its recovery after five to six.
- MailerSend accepts the headers for one-click unsubscribing only on its larger plans. On others the email goes without them, and the link at the bottom remains.

## Alternatives considered

- **Emailing every outage by default.** A flapping check would then write to customers before anyone on the team has looked.
- **A notification channel per page.** Channels are for the team: their alerts carry causes and internal names, and one delivery per channel does not fit a list of thousands.
- **Sending on the default queue.** One announcement to a long list would hold up checks and alerts.
