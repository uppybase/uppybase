# 0026. Common services get a channel of their own, the rest goes through Apprise

- Status: Accepted
- Date: 2026-12-25

## Context

There are far more services that can carry an alert than uppybase could ever support well. Each channel is a form, a message format, a set of secrets to keep out of logs and errors, and an API that changes without telling us. Yet people expect the service they already use to be in the list, and a generic webhook does not help someone whose service wants a particular body.

[Apprise](https://github.com/caronc/apprise-api) already speaks to well over a hundred services, and many people who host their own tools run it.

## Decision

A service gets its own channel when many self-hosters and small teams use it and an alert there gains something from being shaped for it: a priority, a thread per incident, a color, a link. With Pushover, Gotify, Matrix, Mattermost and Google Chat there are now thirteen of those, the generic webhook included.

Everything else goes through the fourteenth: an Apprise server that someone runs themselves. uppybase sends it the alert under a configuration key, optionally with tags. It does not ship Apprise, and it does not accept Apprise addresses such as `mailto://user:password@example.com`: the secrets of those services stay on the Apprise server.

Channels are variants of one enum, matched where they are stored, validated, described and sent. There is no trait or registry to plug into.

## Consequences

- A request for another service is first answered with Apprise. It becomes a channel only when it meets the bar above.
- A new channel names its secrets in `actions::deliveries`, and is added to the tests that look for them in the API, the pages, the log, the failed job and the emails. The compiler asks for the first, but cannot tell whether the right field was named.
- Apprise answers with one status for every service behind a key. If one of them fails, the whole alert counts as failed and is tried again, so the others get it twice. The form advises a channel per tag.
- Someone without an Apprise server can only reach the services with their own channel, or those that take our webhook as it is.

## Alternatives considered

- **Shipping Apprise.** This would reach every service at once, but it is a Python program: another container to run, update and secure for people who mostly need one or two channels.
- **Accepting Apprise addresses in uppybase.** This saves setting up a configuration on the Apprise server, but puts the credentials of any service into one free text field we could neither check nor hide.
- **A channel for every service people ask for.** Each one is small, but they are never finished, and we cannot test most of them against the real thing.
