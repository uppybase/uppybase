import { useEffect, useState } from 'react';

import type { DisplayStatus } from '@/components/status-dot';
import { matchesWords } from '@/lib/search';
import type { MonitorKind } from '@/types';
import type { ServiceStatus } from '@/types/services';

/** Long enough to skip the letters in the middle of a word. */
const SETTLE_MS = 150;

export interface FoundMonitor {
    id: string;
    name: string;
    kind: MonitorKind;
    target: string | null;
    status: DisplayStatus;
    tags: string[];
    group: string | null;
    environment: string | null;
}

export interface Found {
    monitors: FoundMonitor[];
    /** How many monitors match, listed or not. */
    monitors_total: number;
    services: { id: string; name: string; status: ServiceStatus; group: string | null }[];
    status_pages: { id: string; name: string; slug: string; custom_domain: string | null; published: boolean }[];
    groups: { id: string; name: string }[];
    environments: string[];
    tags: string[];
}

const nothing: Found = {
    monitors: [],
    monitors_total: 0,
    services: [],
    status_pages: [],
    groups: [],
    environments: [],
    tags: [],
};

/**
 * Asks the server what matches the words typed so far, while `isOpen`. Until the answer is in, `found` holds what
 * still matches of the last one, so a slow connection never shows or opens something that was not asked for.
 */
export function useServerSearch(typed: string, isOpen: boolean) {
    const term = typed.trim();
    const [answer, setAnswer] = useState<{ term: string; found: Found } | null>(null);
    const [failedTerm, setFailedTerm] = useState<string | null>(null);

    if (!isOpen && (answer || failedTerm !== null)) {
        setAnswer(null);
        setFailedTerm(null);
    }

    useEffect(() => {
        if (!isOpen) {
            return;
        }

        const request = new AbortController();
        const timer = setTimeout(
            () => {
                fetch(`/command-palette/results?${new URLSearchParams({ search: term }).toString()}`, {
                    headers: { Accept: 'application/json' },
                    signal: request.signal,
                })
                    .then((response) => (response.ok ? (response.json() as Promise<Found>) : Promise.reject(response)))
                    .then((found) => {
                        setAnswer({ term, found });
                        setFailedTerm(null);
                    })
                    .catch(() => !request.signal.aborted && setFailedTerm(term));
            },
            term === '' ? 0 : SETTLE_MS,
        );

        return () => {
            clearTimeout(timer);
            request.abort();
        };
    }, [term, isOpen]);

    const hasFailed = failedTerm === term;
    const isAnswered = answer?.term === term;

    return {
        found: answer ? (isAnswered ? answer.found : narrowed(answer.found, term)) : nothing,
        isPending: isOpen && !isAnswered && !hasFailed,
        hasFailed,
    };
}

function narrowed(found: Found, term: string): Found {
    const monitors = found.monitors.filter(({ name, target, group, environment, tags }) =>
        matchesWords(term, [name, target, group, environment, ...tags]),
    );
    const named = (names: string[]) => names.filter((name) => matchesWords(term, [name]));

    return {
        monitors,
        monitors_total: monitors.length,
        services: found.services.filter(({ name, group }) => matchesWords(term, [name, group])),
        status_pages: found.status_pages.filter(({ name, slug, custom_domain }) =>
            matchesWords(term, [name, slug, custom_domain]),
        ),
        groups: found.groups.filter(({ name }) => matchesWords(term, [name])),
        environments: named(found.environments),
        tags: named(found.tags),
    };
}
