import { usePage } from '@inertiajs/react';
import { useEffect, useRef, useState } from 'react';

import type { DisplayStatus } from '@/components/status-dot';
import { urlParam } from '@/hooks/use-search-in-url';

export const monitorSorts = ['name', 'status', 'response', 'uptime'] as const;

export type MonitorSort = (typeof monitorSorts)[number];

interface Sortable {
    status: DisplayStatus;
    avg_response_ms: number | null;
    uptime: number | null;
}

const storageKey = 'overview.sort';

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

const comparers: Record<MonitorSort, (a: Sortable, b: Sortable) => number> = {
    // The server already sends the monitors by name.
    name: () => 0,
    status: (a, b) => urgency[a.status] - urgency[b.status],
    response: (a, b) => byNumber(a.avg_response_ms, b.avg_response_ms, -1),
    uptime: (a, b) => byNumber(a.uptime, b.uptime, 1),
};

function isSort(value: string | null): value is MonitorSort {
    return monitorSorts.some((known) => known === value);
}

/**
 * How the overview is ordered: as the address says, and otherwise as this viewer last chose. Remembering is a
 * convenience, so blocked storage only means it doesn't last.
 */
export function useMonitorSort() {
    const inUrl = urlParam(usePage().url, 'sort');
    const [sort, setSort] = useState<MonitorSort>(isSort(inUrl) ? inUrl : 'name');
    const isGiven = useRef(isSort(inUrl));

    // Read after mounting, so the server render and the first client render agree.
    useEffect(() => {
        if (isGiven.current) {
            return;
        }

        try {
            const stored = localStorage.getItem(storageKey);

            if (isSort(stored)) {
                setSort(stored);
            }
        } catch {
            // Unreadable or blocked storage leaves the monitors by name.
        }
    }, []);

    function choose(next: MonitorSort) {
        setSort(next);

        try {
            localStorage.setItem(storageKey, next);
        } catch {
            // Storage can be blocked; the choice then lasts for this page only.
        }
    }

    return {
        sort,
        choose,
        sorted: <Monitor extends Sortable>(monitors: Monitor[]) => monitors.toSorted(comparers[sort]),
    };
}
