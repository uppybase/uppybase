import { usePage } from '@inertiajs/react';
import { useEffect } from 'react';
import { toast } from 'sonner';

import { t, type MessageKey } from '@/lib/i18n';
import type { Toast } from '@/types';

/** Shows the one-time message a handler flashed for this page, in the variant it asked for. */
export function useFlashToast() {
    const flashed = (usePage().flash as { toast?: Toast } | undefined)?.toast;

    useEffect(() => {
        if (!flashed) {
            return;
        }

        toast[flashed.kind](
            t(`toasts.${flashed.key}` as MessageKey, { name: flashed.name, services: flashed.services ?? 0 }),
            {
                description: flashed.detail ?? undefined,
                // Failures carry detail worth reading, so they stay until dismissed.
                duration: flashed.kind === 'error' ? Infinity : flashed.kind === 'warning' ? 6000 : 4000,
            },
        );
    }, [flashed]);
}
