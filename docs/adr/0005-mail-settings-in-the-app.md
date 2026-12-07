# 0005. Outgoing mail is configured in the app

- Status: Accepted
- Date: 2026-12-05

## Context

uppybase is self-hosted, and an uptime monitor that cannot send mail is of little use. Mail was configured with `MAIL_*` variables in `.env`, which meant editing a file on the server and restarting the containers, with no way to find out whether it worked short of waiting for an alert.

## Decision

An admin sets up mail under **Settings > Mail**: SMTP, Resend, Postmark, MailerSend or Mailgun, the sender, and a test email.

- The settings live in a single-row `mail_settings` table. Passwords and API keys are in a config column encrypted with `APP_KEY` and never serialized.
- Stored settings win over `.env`. While nothing is stored, mail follows the `MAIL_*` variables, and removing the stored settings falls back to them.
- The transport in `src/support/mailer.rs` reads the stored settings on every send, instead of once at startup as the framework's mailers do.

## Consequences

- Mail can be set up and tested without touching the server, including during onboarding.
- A change reaches the queue worker, a separate process, with its next email and needs no restart.
- Mail credentials are in the database and in every backup, encrypted. A restored backup needs the same `APP_KEY` to send mail again.
- The app replaces the framework's mail drivers, so a framework upgrade that changes them needs attention here.
- A stored SMTP password is only kept while host, port and username stay the same, so the form cannot be used to send it to another server.

## Alternatives considered

- **`.env` only.** Nothing to build, but it puts the first hurdle of a new installation on the command line.
