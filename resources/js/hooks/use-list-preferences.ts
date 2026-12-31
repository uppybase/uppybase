import { router, usePage } from '@inertiajs/react';
import { useEffect } from 'react';

import { isSort, type MonitorSort } from '@/lib/monitor-sort';
import { xsrfToken } from '@/lib/xsrf';

/** What someone chose in the list of monitors. The rest depends on how many monitors there are. */
export interface ListPreferences {
    sort: MonitorSort | null;
    /** Whether a group is open, by its id. */
    groups: Record<string, boolean>;
}

/** The id under which the monitors without a group are remembered. */
export const UNGROUPED = '00000000-0000-0000-0000-000000000000';

/** The choices of this person, which follow them to every device. */
export function useListPreferences() {
    const { preferences } = usePage<{ preferences: ListPreferences }>().props;

    const hasNone = preferences.sort === null && Object.keys(preferences.groups).length === 0;

    useEffect(() => {
        if (hasNone) {
            bringOver();
        }
    }, [hasNone]);

    return {
        preferences,
        chooseSort: (sort: MonitorSort) => {
            router.replaceProp('preferences.sort', sort);
            void save({ sort });
        },
        /** `null` leaves the group to the list again. */
        chooseGroup: (id: string, isOpen: boolean | null) => {
            router.replaceProp('preferences.groups', (groups: ListPreferences['groups']) => {
                const { [id]: _, ...others } = groups;

                return isOpen === null ? others : { ...others, [id]: isOpen };
            });
            void save({ groups: [groupChoice(id, isOpen)] });
        },
    };
}

function groupChoice(id: string, isOpen: boolean | null) {
    return { id: id === UNGROUPED ? null : id, is_open: isOpen };
}

/** A plain request rather than an Inertia visit, which would send the whole list again. */
function save(chosen: { sort?: MonitorSort; groups?: ReturnType<typeof groupChoice>[] }) {
    return fetch('/settings/profile/monitor-list', {
        method: 'PUT',
        credentials: 'same-origin',
        // A click right before leaving the page still counts.
        keepalive: true,
        headers: { 'Content-Type': 'application/json', Accept: 'application/json', 'X-XSRF-TOKEN': xsrfToken() },
        body: JSON.stringify(chosen),
    }).catch(() => {
        // Remembering is a convenience; the choice then lasts for this visit.
    });
}

const oldSortKey = 'overview.sort';
const oldGroupsKey = 'overview.collapsed-sections';

/** Choices used to be kept in the browser. The first visit since then hands them to the account. */
function bringOver() {
    try {
        const sort = localStorage.getItem(oldSortKey);
        const folded: unknown = JSON.parse(localStorage.getItem(oldGroupsKey) ?? '[]');
        localStorage.removeItem(oldSortKey);
        localStorage.removeItem(oldGroupsKey);
        const groups = Array.isArray(folded) ? folded.filter((id) => typeof id === 'string') : [];

        if (isSort(sort) || groups.length > 0) {
            void save({
                ...(isSort(sort) ? { sort } : {}),
                groups: groups.map((id) => groupChoice(id === 'ungrouped' ? UNGROUPED : id, false)),
            }).then(() => router.reload({ only: ['preferences'] }));
        }
    } catch {
        // Blocked or unreadable storage holds nothing to bring over.
    }
}
