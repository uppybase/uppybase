import { useEffect, useState, type RefObject } from 'react';

const RETRY_MS = 2000;

/**
 * Holds on to `fresh` while someone is busy in `list`, so live updates do not move what they point at. It comes
 * up to date soon after they are done. Another `key` means they asked for something else, which shows at once.
 */
export function useSteady<T>(
    fresh: T,
    key: string,
    list: RefObject<HTMLElement | null>,
    isPicking: boolean,
    isSame: (a: T, b: T) => boolean,
): T {
    const [held, setHeld] = useState({ key, value: fresh });

    useEffect(() => {
        const catchUp = () => setHeld({ key, value: fresh });

        if (held.key !== key) {
            catchUp();
            return;
        }

        if (isPicking || isSame(held.value, fresh)) {
            return;
        }

        const tryToCatchUp = () => !isInUse(list.current) && catchUp();
        tryToCatchUp();
        // Nothing tells when someone is done, and the next update may take a while.
        const timer = setInterval(tryToCatchUp, RETRY_MS);

        return () => clearInterval(timer);
    }, [fresh, key, held, isPicking, list, isSame]);

    return held.key === key ? held.value : fresh;
}

function isInUse(list: HTMLElement | null): boolean {
    if (!list) {
        return false;
    }

    // Whoever scrolled into the list is reading it, also on a phone, where nothing hovers.
    const isReading = list.getBoundingClientRect().top < 0;

    return isReading || list.matches(':hover') || list.querySelector(':focus-visible, [data-state=open]') !== null;
}
