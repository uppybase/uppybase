import { usePoll } from '@inertiajs/react';
import { useEffect } from 'react';

/**
 * Keeps the given page props fresh. Pages only call this hook, so swapping polling for
 * websockets later happens here without touching them.
 */
export function useLive(props: string[], intervalMs = 5000) {
    usePoll(intervalMs, { only: props });
}

/** The same, for a page that only wants updates some of the time, such as on its first page of results. */
export function useLiveWhile(isLive: boolean, props: string[], intervalMs = 5000) {
    const { start, stop } = usePoll(intervalMs, { only: props }, { autoStart: false });

    useEffect(() => {
        if (isLive) {
            start();
        }

        return stop;
    }, [isLive, start, stop]);
}
