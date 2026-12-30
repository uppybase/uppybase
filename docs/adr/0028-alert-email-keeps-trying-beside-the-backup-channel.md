# 0028. Alert email keeps trying beside the backup channel

- Status: Accepted
- Date: 2026-12-30

## Context

A channel tried an alert a few times within about a minute and then passed it to its backup (0012). For a chat service that is right. Email is different: a mail provider can be over its limit or down for ten minutes, and an email that arrives late is still worth having, above all when the channel has no backup. Without one, the alert was gone.

Trying again has a risk of its own. A provider that took the email but whose answer got lost would send it twice.

## Decision

What a provider answers falls into one of four kinds, in `src/support/mail_verdict.rs`:

- **Temporary**, such as a limit or an outage: the normal attempts of the channel run, waiting as long as the provider asks, up to a minute. After that the backup is told, and the email itself keeps trying for an hour more, in a job of its own.
- **Final**, such as a wrong key or a refused sender, and **suppressed**, when the provider no longer sends to this address: the backup is told at once, as another attempt changes nothing.
- **Unknown**, when nobody can say whether the email left: it is not sent again, and the backup is told.

Every attempt has the same reference (0027).

An email that is still waiting when its outage ends is dropped if the backup was told or the channel heard of the outage in another way. If nobody was told, it still goes out, and says that the outage is over: no recovery follows for a channel that never heard of the outage, and an alert must not disappear without anyone knowing.

The dashboard and the list of channels point out email channels whose backup is missing, turned off, or email as well.

## Consequences

- Someone can hear of an outage twice, from the backup and from the email that came through later. That is better than not at all.
- With a provider that takes no reference (SMTP, Postmark, MailerSend, Mailgun), an email whose answer got lost can arrive twice.
- A delivery that failed can still turn into a sent one within the hour.
- The bundling and the limits of 0012 decide how many alerts there are. This decides only what happens to one of them.

## Alternatives considered

- **More attempts before the backup hears.** Simpler, but the backup would hear of an outage up to an hour late.
- **A second mail provider to fall back on.** It would cover an outage of the first, but means two accounts, two verified senders and two sets of limits. A channel that is not email covers more, for less.
