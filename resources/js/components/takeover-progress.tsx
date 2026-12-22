import { TriangleAlert } from 'lucide-react';
import { useEffect, useState } from 'react';

import { MoveSteps, type MoveStep, type StepState } from '@/components/move-steps';
import { formatBytes } from '@/lib/format';
import { t } from '@/lib/i18n';
import type { TakeoverProgress as Progress, TakeoverStep } from '@/types/moves';

/** The steps of each kind of run, in order, with the sentence for each. */
const STEPS = {
    copy: [
        ['connecting', 'move.progress.copy.connecting'],
        ['copying', 'move.progress.copy.copying'],
        ['restoring', 'move.progress.copy.restoring'],
        ['done', 'move.progress.copy.done'],
    ],
    takeover: [
        ['connecting', 'move.progress.takeover.connecting'],
        ['stopping', 'move.progress.takeover.stopping'],
        ['copying', 'move.progress.takeover.copying'],
        ['restoring', 'move.progress.takeover.restoring'],
        ['activating', 'move.progress.takeover.activating'],
        ['done', 'move.progress.takeover.done'],
    ],
} as const satisfies Record<Progress['kind'], readonly (readonly [TakeoverStep, string])[]>;

/**
 * Follows a copy or takeover while it runs. It asks a route that needs no session and no table,
 * because the database, sessions included, is being replaced meanwhile; a failed answer just means "ask again".
 */
export function useTakeoverProgress(watching: boolean): Progress | null {
    const [progress, setProgress] = useState<Progress | null>(null);

    useEffect(() => {
        if (!watching) {
            return;
        }

        let stopped = false;

        async function ask() {
            try {
                const response = await fetch('/api/move/progress', { headers: { Accept: 'application/json' } });

                if (response.ok && !stopped) {
                    setProgress(((await response.json()) as { progress: Progress | null }).progress);
                }
            } catch {
                // The server is busy putting the copy in place; the next round asks again.
            }
        }

        void ask();
        const timer = setInterval(() => void ask(), 1000);

        return () => {
            stopped = true;
            clearInterval(timer);
        };
    }, [watching]);

    return watching ? progress : null;
}

export function isFinished(progress: Progress | null): boolean {
    return progress !== null && (progress.step === 'done' || progress.error !== null);
}

export function TakeoverProgress({ progress, from }: { progress: Progress | null; from: string }) {
    const kind = progress?.kind ?? 'copy';
    const order = STEPS[kind];
    const reached = progress ? order.findIndex(([step]) => step === progress.step) : 0;
    const failed = progress?.error ?? null;

    const steps: MoveStep[] = order.map(([step, title], index) => {
        let state: StepState = 'pending';

        if (index < reached || progress?.step === 'done') {
            state = 'done';
        } else if (index === reached) {
            state = failed ? 'failed' : 'current';
        }

        return {
            key: step,
            title: t(title, { from: hostOf(from) }),
            state,
            detail: step === 'copying' && progress && index <= reached && received(progress),
        };
    });

    return (
        <div className="grid gap-4" aria-live="polite">
            <MoveSteps steps={steps} />
            {failed && (
                <div role="alert" className="flex gap-3 rounded-lg border border-status-down/40 p-3">
                    <TriangleAlert className="mt-0.5 size-4 shrink-0 text-status-down" />
                    <div className="grid gap-1 text-sm">
                        <p className="font-medium">{t(`move.progress.${kind}.failed`)}</p>
                        <p className="text-muted-foreground">{failed}</p>
                    </div>
                </div>
            )}
        </div>
    );
}

function received(progress: Progress) {
    return progress.received_bytes > 0
        ? t('move.progress.received', { size: formatBytes(progress.received_bytes) })
        : null;
}

function hostOf(address: string) {
    return URL.canParse(address) ? new URL(address).host : address;
}
