import { router, usePage } from '@inertiajs/react';
import { useEffect, useState } from 'react';

/** Long enough to not rewrite the address on every key. */
const SETTLE_MS = 250;

/**
 * Filters that the page applies by itself, kept in its address so a reload, a bookmark or a shared link shows the
 * same. An empty one is left out.
 */
export function useUrlFilters<Key extends string>(keys: readonly Key[]) {
    const { url } = usePage();
    const [filters, setFilters] = useState(() => read(url, keys));
    const target = write(url, filters);

    useEffect(() => {
        if (target === url) {
            return;
        }

        const timer = setTimeout(
            () => router.replace({ url: target, preserveScroll: true, preserveState: true, preserveFlash: true }),
            SETTLE_MS,
        );

        return () => clearTimeout(timer);
    }, [target, url]);

    return {
        filters,
        set: (key: Key, value: string) => setFilters((current) => ({ ...current, [key]: value })),
        clear: () => setFilters(read('', keys)),
    };
}

function read<Key extends string>(url: string, keys: readonly Key[]): Record<Key, string> {
    const params = new URLSearchParams(url.split('?')[1]);

    return Object.fromEntries(keys.map((key) => [key, params.get(key) ?? ''])) as Record<Key, string>;
}

function write(url: string, filters: Record<string, string>): string {
    const [path, query] = url.split('?');
    const params = new URLSearchParams(query);

    if (Object.entries(filters).every(([key, value]) => (params.get(key) ?? '') === value)) {
        return url;
    }

    for (const [key, value] of Object.entries(filters)) {
        if (value === '') {
            params.delete(key);
        } else {
            params.set(key, value);
        }
    }

    return params.size === 0 ? path : `${path}?${params.toString()}`;
}
