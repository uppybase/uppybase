import { useSyncExternalStore } from 'react';

// Tailwind's `sm` breakpoint, so a layout decided in script changes where the `max-sm:` classes do.
const query = '(max-width: 639.98px)';

function subscribe(onChange: () => void) {
    const media = window.matchMedia(query);
    media.addEventListener('change', onChange);

    return () => media.removeEventListener('change', onChange);
}

/** Whether the screen is as narrow as a phone. False while rendering on the server. */
export function useIsPhone(): boolean {
    return useSyncExternalStore(
        subscribe,
        () => window.matchMedia(query).matches,
        () => false,
    );
}
