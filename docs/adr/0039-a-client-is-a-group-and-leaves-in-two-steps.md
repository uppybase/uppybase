# 0039. A client is a group, and leaves in two steps

- Status: Accepted
- Date: 2026-12-30

## Context

An agency with hundreds of sites thinks in clients: what is wrong at this one, and what has to go when it leaves. Monitors, services, status pages, maintenance and channels each have their own list, and one client is spread over all of them. Doing it by hand forgets things, and deleting by hand takes something that another client needed too.

## Decision

There is no record for a client. The group is it, and has a page with everything about its monitors.

What belongs to a group is not stored but worked out each time. Something is only of the group when nobody else has a part in it: a service whose monitors are all in the group and that no other service depends on, a status page that shows nothing else, planned maintenance that covers nothing else, a channel that no other monitor, automation or channel uses. When in doubt it is shared, and shared things are named and stay.

Offboarding is two steps. The first pauses the monitors and takes the group's own pages offline, and `group_offboardings` keeps which ones it changed, so taking it back restores those and nothing that was already off. Whatever someone switches on again themselves leaves that record, so what they choose next stays; with nothing left in it the offboarding is over. The second deletes, only after the first and with the name typed. Both carry a fingerprint of what the person saw, and refuse when that is no longer what there is.

What the first step switched off and is no longer only of the group by the second, such as a monitor that moved, is switched on again, and the page names it first. While a group is being offboarded it cannot be deleted in another way, as the record would go with it.

## Consequences

- Taking a group off shared pages is not undone by taking back; the page says so.
- A channel counts as shared as long as any other monitor alerts all channels, so it is left behind more often than needed.
- Maintenance that is over, and automations that name the group, are left.
- Terraform or Ansible makes things again unless they go there too. The page counts them by tool and scope, and does not stop anyone, as in [0033](0033-managed-by-is-a-note-not-a-lock.md).
- It is not in the API. A tool removes what it made itself.

## Alternatives considered

- A record for clients above groups. It would be a second way to say the same, and everyone would have to sort their monitors again.
- Deleting at once with a bin to restore from. All history would have to be kept and hidden everywhere, for something a backup already covers.
