# 0011. Imports from other tools convert to the own format first

- Status: Accepted
- Date: 2026-12-07

## Context

Monitors can be exported to a JSON file and imported again, with a preview that shows per entry whether it is new, already there or invalid before anything is created. People switching from Uptime Kuma or UptimeRobot want to bring their monitors along, and each of those tools has its own file format.

## Decision

There is one import path. A file from another tool is converted to uppybase's own import format in `src/actions/monitor_sources.rs`, and from there it goes through the same validation, preview and duplicate detection as an own export (`src/actions/monitor_transfer.rs`).

Supported sources are an Uptime Kuma 1.x backup and UptimeRobot monitors, as its bulk upload sheet or as its API returns them. The export leaves out secrets and history.

## Consequences

- Adding a tool means writing one converter. The preview, the skipping of duplicates and the creation of monitors need no change.
- A setting the own format cannot express is lost or approximated in conversion: timeouts longer than a check here may take are shortened, for example. Supporting such a setting means extending the own format first.
- The own format is a compatibility surface. People keep export files, so a change to it must keep reading older files.
- Only monitors move. History, incidents and secrets such as notification credentials are not imported, so alerts must be set up again after a switch.
