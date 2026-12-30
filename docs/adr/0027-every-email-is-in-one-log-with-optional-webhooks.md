# 0027. Every email is in one log, and a provider may report what became of it

- Status: Accepted
- Date: 2026-12-30

## Context

An installation sends alerts, news to subscribers, invitations, password resets and warnings to its admins, through whichever provider its admin chose (0005). What became of an email was scattered: an alert had its delivery, a mailing its own rows, and an invitation nothing at all. Someone who missed an email had to look in the dashboard of the provider, and an alert that bounced counted as sent.

Providers can report what happened to an email with a webhook, each in its own words and with its own signature. Not everyone can use those: a server at home may not be reachable from outside, and SMTP has none.

## Decision

Every email has one row in `mail_messages`, whatever its kind and provider. The transport in `src/support/mailer.rs` writes it, so an email cannot leave without it.

- **The id of the row is the reference of the email.** It is the id of the alert delivery or subscriber delivery behind it, or a new one, and every attempt at the same email shares it. A provider that takes a reference (Shipmail, Resend) sends a repeated one once.
- **What an email is for travels beside it**, as a transport option. It is not a header, so it never reaches the recipient.
- **The log has the recipient and the subject, never the text**, which can hold a link that resets a password. Rows go after `MAIL_LOG_RETENTION_DAYS`, 30 by default. The address of someone who follows no page any more is taken out at once.
- **Webhooks are optional and there is one address per provider**, `/webhooks/mail/{provider}`. Shipmail and MailerSend are supported. Each has a secret in `mail_webhooks`, encrypted, apart from the mail settings: reports about emails sent before a switch to another provider keep coming for days. Nothing without a valid signature is read.
- **A status only moves forward.** Reports arrive late, twice and out of order, so one counts only when it says the email got further than the log knows.
- **Delivered means that the mail server of the recipient took it**, and the page says so. It may still be in the spam folder.
- **An alert that bounced goes to the backup channel** of its channel, once, unless the outage is over by then.

Writing the log never stops an email. When the database refuses the row, the email still leaves.

## Consequences

- Without a webhook the log ends at "Sent".
- Another provider's webhooks take an entry in `src/support/mail_webhooks.rs`: how it signs, and which of its events mean what. The table and the page stay as they are.
- `mail_webhooks.secret` is one of the secret columns a server move carries along (0021). A server that was left passes webhooks on to the new one (0023), which checks the signature itself.
- An admin can read who was emailed what subject and when. Backups hold that too.
- Events in the general log about failed and bounced email say no address, and come once an hour per kind and provider.

## Alternatives considered

- **A table per provider.** It would follow each provider closely, but every page and every rule about alerts would have to know all of them.
- **Asking the provider's API for the status.** It works behind a firewall, but takes a request per email out of the same limit that sending uses.
- **Keeping the text of emails.** Handy to look back, but it would put password reset links and invitations in the database and in every backup.
