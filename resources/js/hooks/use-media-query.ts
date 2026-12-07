import { useSyncExternalStore } from 'react';

/** Whether a media query matches, following it as the window changes. False while rendering on the server. */
export function useMediaQuery(query: string): boolean {
    return useSyncExternalStore(
        (notify) => {
            const media = window.matchMedia(query);

            media.addEventListener('change', notify);

            return () => media.removeEventListener('change', notify);
        },
        () => window.matchMedia(query).matches,
        () => false,
    );
}
