import { useEffect, useMemo, useState } from 'react';

import { useMediaQuery } from '@/hooks/use-media-query';
import type { RunTrace } from '@/types/automations';

const slowest = 800;
const fastest = 250;
const longest = 8000;

export interface TracePlayback {
    /** The trace up to the step that is playing; the whole trace once it is done. */
    trace: RunTrace | null;
    /** The node the playback is at, or null when it is done. */
    active: string | null;
}

/**
 * Plays a finished trace back one step at a time. A test run is over in a moment, so without
 * this the path lights up all at once and nobody sees which way it went.
 */
export function useTracePlayback(trace: RunTrace | null): TracePlayback {
    const reduced = useMediaQuery('(prefers-reduced-motion: reduce)');
    const runId = trace?.run.id ?? null;
    const total = trace?.steps.length ?? 0;
    const [progress, setProgress] = useState<{ runId: string | null; done: number }>({ runId: null, done: 0 });
    const done = reduced ? total : progress.runId === runId ? progress.done : 0;
    const playing = done < total;

    useEffect(() => {
        if (!runId || !playing) {
            return;
        }

        const delay = Math.max(fastest, Math.min(slowest, longest / total));
        const timer = window.setTimeout(() => setProgress({ runId, done: done + 1 }), delay);

        return () => window.clearTimeout(timer);
    }, [runId, done, total, playing]);

    return useMemo(() => {
        if (!trace || !playing) {
            return { trace, active: null };
        }

        return {
            trace: {
                run: { ...trace.run, status: 'running', error: null },
                steps: trace.steps.slice(0, done + 1),
            },
            active: trace.steps[done].node_id,
        };
    }, [trace, playing, done]);
}
