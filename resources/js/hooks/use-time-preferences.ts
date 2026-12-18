import { usePage } from '@inertiajs/react';

import { setTimePreferences } from '@/lib/format';
import type { SharedProps } from '@/types';

/**
 * Makes the times on the page follow the signed-in person's time zone and clock. A layout calls it while
 * rendering, so the choice is in place before the page inside formats its first time.
 */
export function useTimePreferences() {
    setTimePreferences(usePage<SharedProps>().props.auth?.user);
}
