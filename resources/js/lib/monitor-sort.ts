import type { DisplayStatus } from '@/components/status-dot';

export const monitorSorts = ['name', 'status', 'response', 'uptime'] as const;

export type MonitorSort = (typeof monitorSorts)[number];

export function isSort(value: unknown): value is MonitorSort {
    return monitorSorts.some((known) => known === value);
}

interface Sortable {
    status: DisplayStatus;
    avg_response_ms: number | null;
    uptime: number | null;
}

// What needs a look comes first.
const urgency: Record<DisplayStatus, number> = {
    down: 0,
    degraded: 1,
    maintenance: 2,
    pending: 3,
    up: 4,
    paused: 5,
};

/** Unknown values sort last, whichever way the known ones run. */
function byNumber(a: number | null, b: number | null, direction: 1 | -1): number {
    if (a === null || b === null) {
        return a === b ? 0 : a === null ? 1 : -1;
    }

    return (a - b) * direction;
}

export const comparers: Record<MonitorSort, (a: Sortable, b: Sortable) => number> = {
    // The server already sends the monitors by name.
    name: () => 0,
    status: (a, b) => urgency[a.status] - urgency[b.status],
    response: (a, b) => byNumber(a.avg_response_ms, b.avg_response_ms, -1),
    uptime: (a, b) => byNumber(a.uptime, b.uptime, 1),
};
