# 0033. `managed_by` is a note, not a lock

- Status: Accepted
- Date: 2026-12-30

## Context

When Terraform or Ansible keeps some of the monitors and people make others by hand, two things go wrong. A tool that removes what is no longer in its configuration cannot tell its own records from those of others. And someone who changes a monitor by hand does not know that the next run undoes it.

## Decision

Everything that can have a key also has `managed_by`: a `tool`, and optionally a `scope` that says which of the tool's configurations it is. It is set and returned by the API and can be filtered on. uppybase does not act on it: anyone who may change a record may still change this one, and its marker.

## Consequences

- A tool finds its own with `?managed_by=ansible/production`, and has to limit itself to those when it deletes. An empty filter is refused, as it would otherwise list everything.
- The interface can later say that a record is kept elsewhere, without a change to the data.
- The value is as reliable as whoever sent it. It must not decide what someone is allowed to do.

## Alternatives considered

- Refusing changes by hand. During an outage somebody has to be able to pause a monitor without finding the repository first.
- Deriving it from the API key that made the record. Keys are rotated and shared, and one key may serve several configurations.
- A tag. Tags show on pages and in alerts, and anyone tidying them up would break the tool.
