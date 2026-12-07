import { TriangleAlert } from 'lucide-react';

import { t } from '@/lib/i18n';

/** Whether the scheduler and the queue worker that run the checks have reported in lately. */
export interface Engine {
    scheduler: boolean;
    worker: boolean;
}

/** Says which background process is not running and how to start it. */
export function EngineWarning({ engine }: { engine: Engine }) {
    const reason = !engine.scheduler && !engine.worker ? 'both' : !engine.scheduler ? 'scheduler' : 'worker';

    return (
        <div
            role="alert"
            className="mt-6 flex items-start gap-3 rounded-xl border border-status-degraded/40 bg-status-degraded/10 px-5 py-4"
        >
            <TriangleAlert className="mt-0.5 size-5 shrink-0 text-status-degraded" />
            <div className="grid gap-1 text-sm">
                <p className="font-medium">{t('monitors.engine.title')}</p>
                <p className="text-muted-foreground">{t(`monitors.engine.${reason}`)}</p>
                <p className="text-muted-foreground">
                    {reason === 'both'
                        ? t('monitors.engine.hintBoth', { scheduler: 'schedule:work', worker: 'queue:work' })
                        : reason === 'scheduler'
                          ? t('monitors.engine.hintScheduler', { command: 'schedule:work' })
                          : t('monitors.engine.hintWorker', { command: 'queue:work' })}
                </p>
            </div>
        </div>
    );
}
