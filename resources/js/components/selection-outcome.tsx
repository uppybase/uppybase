import { Link, usePage } from '@inertiajs/react';
import { useState } from 'react';

import { Button } from '@/components/ui/button';
import {
    Dialog,
    DialogClose,
    DialogContent,
    DialogDescription,
    DialogFooter,
    DialogHeader,
    DialogTitle,
} from '@/components/ui/dialog';
import { t } from '@/lib/i18n';
import type { Toast } from '@/types';

/** Shows which monitors a change to a selection left alone, and why. Without any, a toast says enough. */
export function SelectionOutcome() {
    const flashed = (usePage().flash as { toast?: Toast } | undefined)?.toast;
    const [seen, setSeen] = useState<Toast | null>(null);
    const [outcome, setOutcome] = useState<Toast | null>(null);

    if (flashed?.skipped?.length && flashed !== seen) {
        setSeen(flashed);
        setOutcome(flashed);
    }

    const skipped = outcome?.skipped ?? [];
    const total = skipped.reduce((sum, { count }) => sum + count, 0);

    return (
        <Dialog open={outcome !== null} onOpenChange={(open) => !open && setOutcome(null)}>
            <DialogContent>
                <DialogHeader>
                    <DialogTitle>{t('monitors.selection.outcome.title', { count: total })}</DialogTitle>
                    <DialogDescription>
                        {[
                            t('monitors.selection.outcome.changed', { count: outcome?.name ?? 0 }),
                            outcome?.unchanged &&
                                t('monitors.selection.outcome.unchanged', { count: outcome.unchanged }),
                            outcome?.silenced && t('monitors.selection.outcome.silenced', { count: outcome.silenced }),
                        ]
                            .filter(Boolean)
                            .join(' ')}
                    </DialogDescription>
                </DialogHeader>
                <div className="grid max-h-[50vh] gap-4 overflow-y-auto">
                    {skipped.map(({ reason, count, monitors }) => (
                        <section key={reason}>
                            <h3 className="text-sm font-medium">
                                {t(`monitors.selection.outcome.reasons.${reason}`)}{' '}
                                <span className="text-muted-foreground tabular-nums">({count})</span>
                            </h3>
                            <ul className="mt-1.5 grid gap-1 text-sm">
                                {monitors.map((monitor) => (
                                    <li key={monitor.id} className="min-w-0">
                                        <Link
                                            href={`/monitors/${monitor.id}`}
                                            className="block truncate text-muted-foreground outline-none hover:text-foreground hover:underline focus-visible:underline"
                                        >
                                            {monitor.name}
                                        </Link>
                                    </li>
                                ))}
                                {count > monitors.length && (
                                    <li className="text-subtle">
                                        {t('monitors.selection.outcome.more', { count: count - monitors.length })}
                                    </li>
                                )}
                            </ul>
                        </section>
                    ))}
                </div>
                <DialogFooter>
                    <DialogClose asChild>
                        <Button>{t('monitors.selection.outcome.close')}</Button>
                    </DialogClose>
                </DialogFooter>
            </DialogContent>
        </Dialog>
    );
}
