import { router } from '@inertiajs/react';
import { useCallback, useEffect, useRef, useState } from 'react';

export type SaveState = 'saved' | 'pending' | 'saving' | 'invalid' | 'failed';

/**
 * Saves `data` with a PUT a moment after it stops changing. One save runs at a time; whatever
 * changed meanwhile goes in the next. `flush` saves at once and resolves when everything is stored.
 */
export function useAutosave(url: string, data: object, only: string[], delay = 800) {
    const serialized = JSON.stringify(data);
    const latest = useRef(serialized);
    const saved = useRef(serialized);
    const inFlight = useRef(false);
    const timer = useRef<ReturnType<typeof setTimeout> | null>(null);
    const waiters = useRef<(() => void)[]>([]);
    const [state, setState] = useState<SaveState>('saved');

    latest.current = serialized;

    const save = useCallback(() => {
        if (timer.current) {
            clearTimeout(timer.current);
            timer.current = null;
        }

        if (inFlight.current) {
            return;
        }

        if (latest.current === saved.current) {
            setState((current) => (current === 'pending' ? 'saved' : current));
            waiters.current.splice(0).forEach((resolve) => resolve());

            return;
        }

        const body = latest.current;
        let outcome: SaveState = 'saved';

        inFlight.current = true;
        setState('saving');

        router.put(url, JSON.parse(body), {
            preserveState: true,
            preserveScroll: true,
            only,
            async: true,
            showProgress: false,
            onSuccess: () => {
                saved.current = body;
            },
            onError: () => {
                // Rejected input, such as an empty name: keep it, show why, try again on the next change.
                saved.current = body;
                outcome = 'invalid';
            },
            onHttpException: () => {
                outcome = 'failed';

                return false;
            },
            onNetworkError: () => {
                outcome = 'failed';

                return false;
            },
            onFinish: () => {
                inFlight.current = false;

                if (outcome === 'failed') {
                    setState('failed');
                    waiters.current.splice(0).forEach((resolve) => resolve());
                } else if (latest.current !== saved.current) {
                    save();
                } else {
                    setState(outcome);
                    waiters.current.splice(0).forEach((resolve) => resolve());
                }
            },
        });
    }, [url, only]);

    useEffect(() => {
        if (serialized === saved.current) {
            return;
        }

        setState('pending');
        timer.current = setTimeout(save, delay);

        return () => {
            if (timer.current) {
                clearTimeout(timer.current);
            }
        };
    }, [serialized, save, delay]);

    const flush = useCallback(
        () =>
            new Promise<void>((resolve) => {
                if (latest.current === saved.current && !inFlight.current) {
                    resolve();

                    return;
                }

                waiters.current.push(resolve);
                save();
            }),
        [save],
    );

    /** Treats `data` as stored, after the server replaced it (a restored version). */
    const adopt = useCallback((next: object) => {
        saved.current = JSON.stringify(next);
        latest.current = saved.current;
        setState('saved');
    }, []);

    // Leaving with changes not yet stored: store them first, then go.
    useEffect(() => {
        const leave = (event: BeforeUnloadEvent) => {
            if (latest.current !== saved.current || inFlight.current) {
                event.preventDefault();
            }
        };

        const removeBefore = router.on('before', (event) => {
            const visit = event.detail.visit;
            const isLeaving = visit.method === 'get' && visit.url.pathname !== window.location.pathname;

            if (isLeaving && (latest.current !== saved.current || inFlight.current)) {
                event.preventDefault();
                void flush().then(() => router.visit(visit.url.href));
            }
        });

        window.addEventListener('beforeunload', leave);

        return () => {
            removeBefore();
            window.removeEventListener('beforeunload', leave);
        };
    }, [flush]);

    return { state, flush, retry: save, adopt };
}
