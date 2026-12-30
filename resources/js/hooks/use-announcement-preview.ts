import { useEffect, useState } from 'react';

import { xsrfToken } from '@/lib/xsrf';
import type { AnnouncementPreview } from '@/types/announcements';

/** Which pages the server finds for this. What it says is null while it has not answered. */
export function useAnnouncementPreview(pages: object) {
    const body = JSON.stringify({ pages });
    const [round, setRound] = useState(0);
    const [answer, setAnswer] = useState<{ to: string; preview: AnnouncementPreview | null } | null>(null);
    const question = `${round} ${body}`;

    useEffect(() => {
        const request = new AbortController();
        const timer = setTimeout(() => {
            fetch('/announcements/preview', {
                method: 'POST',
                credentials: 'same-origin',
                headers: {
                    'Content-Type': 'application/json',
                    Accept: 'application/json',
                    'X-XSRF-TOKEN': xsrfToken(),
                },
                body,
                signal: request.signal,
            })
                .then((response) => (response.ok ? response.json() : Promise.reject(new Error(response.statusText))))
                .then((preview: AnnouncementPreview) => setAnswer({ to: question, preview }))
                .catch(() => !request.signal.aborted && setAnswer({ to: question, preview: null }));
        }, 300);

        return () => {
            clearTimeout(timer);
            request.abort();
        };
    }, [body, question]);

    const isAnswered = answer?.to === question;

    return {
        preview: isAnswered ? answer.preview : null,
        hasFailed: isAnswered && answer.preview === null,
        /** Asks again, for when the pages may have changed. */
        refresh: () => setRound((current) => current + 1),
    };
}
