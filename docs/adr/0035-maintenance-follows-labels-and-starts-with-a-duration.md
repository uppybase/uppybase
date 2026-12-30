# 0035. Maintenance follows labels, and a deploy starts it with a duration

- Status: Accepted
- Date: 2026-12-30

## Context

A window covered every monitor or a list of ids. Someone who deploys to a customer with forty sites had to look up forty ids first, and the list was out of date as soon as a site was added. A window also needed a start and an end by the clock of the machine that deploys, and a second deploy with the same key was refused or changed a window that was already over.

A deploy script has to be able to repeat every request, and to break off at any moment without leaving monitors silenced.

## Decision

**What a window covers.** A window has a selector beside its list of monitors: tags, groups, environments and services. A monitor has to match every field that is set, and matches a field with any of its names. It is evaluated each time it is needed and never written out as a list, in one place, `actions::coverage`.

- Monitors named one by one come on top of the selector instead of narrowing it. That keeps the meaning of `monitor_ids`, and a window can never cover more because a listed monitor was deleted.
- The selector is stored with the ids of its labels and the names they had. A label that is renamed is followed. One that is deleted stays in the selector and matches nothing, so the window shrinks. Read back, it still has its last name, and sending that is refused instead of quietly covering more.
- An unknown name, an unknown field and an empty list are refused. Nothing is created for a selector.
- Work that starts now over nothing is refused, as its author believes the monitors are quiet. A window for later, or one that repeats, may still be waiting for its monitors; the answer and the form say how many match now.

**How a deploy starts.** `duration_minutes` starts work now by the clock of the server, for a day at most, as long as one occurrence of a repeating window. Starting with a key that exists goes on with the window in progress, for at least that long from now, or starts one that is over again on the same record. It never replaces a window that repeats or is still to come. A renewal says how long the work should at least go on, so it can be repeated; it does not bring back work that is over. Finishing work that is over changes nothing.

**When it ends.** Finishing makes the covered monitors due at once, also when no round of the scheduler came by during the work. A push monitor that leaves a window, because it lost the tag or the window was deleted, is treated just as after the end of a window.

**What a push monitor may expect of its job.** A run that was not due before the end of the work keeps its own deadline. One that was due before that, or had started, may have failed because of the work, so the job gets its full time again. It gets that once in one silence, or a deploy every day would put off the alert for ever. From then on until the job is heard of, its deadline stands, and further work leaves it at least five minutes to report. A job that reports during the work is noted as heard of, though nothing is recorded and nobody is alerted, so one that always runs then is not missed.

## Consequences

- A monitor that gets the tag during the work is covered from the next check on, and one that loses it is checked again.
- What a window covered in the past is not known once labels change. The list and the API therefore give no number for a window that is over; the log has the number at the start. Uptime and status pages do not look at past windows, so nothing there changes ([0001](0001-uptime-is-time-outside-incidents.md)). Only the deadline of a push monitor looks back, and by its present labels.
- A job that stopped and was due during daily work is noticed a day later than it would be without that work.
- A job that only ever reports during work never gets a new result, so a monitor that was down stays down until it is heard of outside of it.
- A check reads the windows in progress and the labels of its own monitor. An alert or outage asks only about the monitors it concerns. The overviews read who carries the labels that windows in progress follow, in a fixed number of queries.
- Two deploys at the same moment need a key each. With one key the first to finish ends the work of both.
- `duration_minutes` does not belong in a configuration that is applied every hour: it would start work every hour.

## Alternatives considered

- Writing the matching monitors to the list at the start. A site that a deploy adds would alert, and a repeating window would be out of date for good.
- Ids that narrow the selector down. Existing windows would mean something else, and an id that disappears would widen them.
- Storing only names. A renamed tag would stop matching in the middle of a deploy.
- Removing a deleted label from the selector. "Tag acme in production" would become all of production.
- A new window for every deploy. Then the script has to keep an id between its steps, and a request that is sent again leaves a second window behind.
