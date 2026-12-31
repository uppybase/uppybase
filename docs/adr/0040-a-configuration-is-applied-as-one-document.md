# 0040. A configuration is applied as one document

- Status: Accepted
- Date: 2026-12-31

## Context

A tool that keeps many monitors had to send a request for each, and to work out by itself what differs, what is new and what is gone. It cannot do that well: it never sees a secret, does not know what the server makes of a field that is left out, and stops halfway when a request fails. Every tool would do it in its own way.

## Decision

`POST /api/v1/apply` takes a document with everything a tool keeps. The server compares it with what is stored, and carries out the difference in one transaction. `POST /api/v1/apply/preview` tells that difference. Both make the plan with the same code, and it compares with the code that the forms and the rest of the API save with.

- **The document has a version and types of its own.** An unknown field or a number sent as text is an error, as a typing error that is ignored looks like success. The rest of the API stays as loose as it was. What a left out field stands for is part of the version and never changes within it.
- **A document from a newer version is refused as a whole.** `unknown_field` and `unknown_value` tell what this version does not have, next to its own version number. Applying the rest would look like success while a check or an alert is missing.
- **Left out means the default**, not what is stored, or the document would not say what the installation looks like. The exceptions are what people switch by hand (whether a monitor is paused or a channel enabled) and secrets, which nobody can read back. A secret is kept as [0037](0037-stored-secrets-stay-with-their-server.md) says.
- **A document answers for one `managed_by`.** It does not touch records of others, unless it asks to take them over. [0033](0033-managed-by-is-a-note-not-a-lock.md) still holds for everything else: a person can change any record, and the next run changes it back.
- **Clearing up is asked for, and has a limit.** What the document no longer names is only told. With `prune` it is paused or deleted, no more than `max_prunes` at once, and never everything of a kind unless that is said. What something else uses stays, and a channel stays on for as long as a monitor, an automation or another channel outside the plan counts on it.
- **`pruned_at` says that a configuration switched a record off.** Only such a record is switched on again when the document names it. Everything else that pauses or resumes a monitor clears it, so one that a person paused stays paused.
- **A key that may only read is not told whether a secret differs.** It could find a secret by guessing, so it gets the names of all secrets it sent and nothing more. The fingerprint of a plan leaves secrets out for every key, so a preview with one key fits an apply with another.
- **Runs of the same `managed_by` take turns**, by an advisory lock that is taken before anything is read. Then only the rows that change are held, in the order of [0039](0039-a-client-is-a-group-and-leaves-in-two-steps.md), and the plan is made again from what they are by then.
- **What is stored can be told as a document.** `GET /api/v1/configuration` leaves out what is the default, and secrets. An export that is sent back changes nothing, and that holds for every kind of record, probe and channel: a test says so. What a document cannot say comes along as a note.

## Consequences

- A new field of a monitor has to be added to the document, the comparison, the export and the reference as well. A default that changes in the API does not change in version 1 of the document.
- New code that pauses, resumes, publishes, unpublishes, enables or disables a record has to clear `pruned_at`.
- A document that is applied holds the rows it changes until all of them are written. Checks of those monitors wait for that; others go on.
- Deleting a monitor takes its results along, and nobody can wait for that when there are many: five hundred with a month of checks every five minutes, over four million rows, took 17 seconds in the request. So more than ten are only let go. They are paused, lose their key and `managed_by`, and are taken out of services, status pages and maintenance, all in the transaction; the worker deletes them after it. The answer calls them `queued`. The next run does not see them, and a key that comes back makes a new monitor. If the worker fails they are left as paused monitors that nothing keeps, and the log says so.
- What visitors see on a status page is cached. A run forgets that as soon as it is done, and also has the worker do it, for when it is stopped in between.
- Two services, or two status pages, cannot trade a name, an address or a monitor in one run: whichever is written first is in the way of the other. The answer says what has it, and it takes two runs.
- A key that is taken by someone else during a run undoes the run with a `409`. Reserving thousands of keys first would take a lock for each.
- Work that starts now, with a duration, is no part of a document: every run would start it again. A deploy script keeps starting and finishing its own window.

## Alternatives considered

- Working out the difference in each tool. The secrets, the defaults and the races are then every tool's problem.
- Many requests with a key each, as [0032](0032-scripts-name-records-by-a-key-of-their-own.md) made possible. It stays for scripts that keep a few records. For a thousand it is a thousand transactions, and none of them knows what is gone.
- Deleting what is gone by default. A document that lost half its lines would delete half the monitors, with their history.
