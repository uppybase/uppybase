import { EmptyState } from '@/components/empty-state';
import { Head, Link, router } from '@inertiajs/react';
import { Check, Plus, Wrench } from 'lucide-react';
import { useState } from 'react';
import type { ReactNode } from 'react';

import {
    AlertDialog,
    AlertDialogAction,
    AlertDialogCancel,
    AlertDialogContent,
    AlertDialogDescription,
    AlertDialogFooter,
    AlertDialogHeader,
    AlertDialogTitle,
} from '@/components/ui/alert-dialog';

import { Button } from '@/components/ui/button';
import { useIsAdmin } from '@/hooks/use-is-admin';
import { AppLayout } from '@/layouts/app-layout';
import { t } from '@/lib/i18n';
import { formatSchedule, formatSelector, formatWindow } from '@/lib/maintenance';
import { cn } from '@/lib/utils';
import type { MaintenanceState, MaintenanceWindowSummary } from '@/types/maintenance';

const states: MaintenanceState[] = ['active', 'upcoming', 'past'];

export default function Index({ windows }: { windows: MaintenanceWindowSummary[] }) {
    const isAdmin = useIsAdmin();

    return (
        <>
            <Head title={t('maintenance.title')} />

            <div className="flex flex-wrap items-start justify-between gap-4">
                <div>
                    <h1 className="text-2xl font-semibold tracking-tight">{t('maintenance.title')}</h1>
                    <p className="mt-1 max-w-2xl text-sm text-muted-foreground">{t('maintenance.description')}</p>
                </div>
                {isAdmin && (
                    <Button asChild size="sm">
                        <Link href="/maintenance/create">
                            <Plus /> {t('maintenance.new')}
                        </Link>
                    </Button>
                )}
            </div>

            {windows.length === 0 ? (
                <EmptyState
                    className="mt-6"
                    icon={Wrench}
                    tone="maintenance"
                    title={t('maintenance.empty.title')}
                    description={t('maintenance.empty.description')}
                >
                    {isAdmin && (
                        <Button asChild size="sm" variant="outline">
                            <Link href="/maintenance/create">
                                <Plus /> {t('maintenance.new')}
                            </Link>
                        </Button>
                    )}
                </EmptyState>
            ) : (
                states.map((state) => {
                    const group = windows.filter((window) => window.state === state);
                    // Upcoming work reads soonest first; the server sends everything latest first.
                    const ordered =
                        state === 'upcoming'
                            ? [...group].sort((a, b) =>
                                  (a.next?.starts_at ?? '').localeCompare(b.next?.starts_at ?? ''),
                              )
                            : group;

                    return (
                        group.length > 0 && (
                            <section key={state} className="mt-6">
                                <h2 className="mb-2 text-xs font-medium tracking-wide text-subtle uppercase">
                                    {t(`maintenance.state.${state}`)}
                                </h2>
                                <ul className="divide-y rounded-xl border bg-card">
                                    {ordered.map((window) => (
                                        <WindowRow key={window.id} window={window} isAdmin={isAdmin} />
                                    ))}
                                </ul>
                            </section>
                        )
                    );
                })
            )}
        </>
    );
}

Index.layout = (page: ReactNode) => <AppLayout>{page}</AppLayout>;

function WindowRow({ window, isAdmin }: { window: MaintenanceWindowSummary; isAdmin: boolean }) {
    return (
        <li className="flex flex-wrap items-start gap-4 px-5 py-4">
            <span
                className={cn(
                    'mt-1.5 size-2.5 shrink-0 rounded-full',
                    window.state === 'past' ? 'bg-status-paused' : 'bg-status-maintenance',
                )}
            />
            <div className="grid min-w-0 flex-1 gap-1">
                <span className={cn('font-medium', window.state === 'past' && 'text-muted-foreground')}>
                    {window.title}
                </span>
                {window.recurrence ? (
                    <>
                        <span className="font-mono text-xs text-muted-foreground">
                            {formatSchedule(window.recurrence)}
                        </span>
                        {window.next && (
                            <time dateTime={window.next.starts_at} className="text-xs text-muted-foreground">
                                {t(window.state === 'active' ? 'maintenance.now' : 'maintenance.next', {
                                    time: formatWindow(window.next.starts_at, window.next.ends_at),
                                })}
                            </time>
                        )}
                    </>
                ) : (
                    <time dateTime={window.starts_at} className="font-mono text-xs text-muted-foreground">
                        {formatWindow(window.starts_at, window.ends_at)}
                    </time>
                )}
                <span className="text-xs text-subtle">{describeCoverage(window)}</span>
                {window.description && <p className="text-sm text-muted-foreground">{window.description}</p>}
            </div>
            {isAdmin && (
                <div className="flex flex-wrap gap-2">
                    {window.state === 'active' && <FinishButton window={window} />}
                    {window.state === 'active' && !window.recurrence && (
                        <Button
                            variant="outline"
                            size="sm"
                            aria-label={t('maintenance.extendLabel')}
                            onClick={() =>
                                router.post(
                                    `/maintenance/${window.id}/extension`,
                                    { minutes: 30 },
                                    { preserveScroll: true },
                                )
                            }
                        >
                            {t('maintenance.extend')}
                        </Button>
                    )}
                    {window.state === 'past' && !window.recurrence && (
                        <Button variant="outline" size="sm" asChild>
                            <Link href={`/maintenance/create?from=${window.id}`}>{t('maintenance.planAgain')}</Link>
                        </Button>
                    )}
                    <Button variant="outline" size="sm" asChild>
                        <Link href={`/maintenance/${window.id}/edit`}>{t('maintenance.edit')}</Link>
                    </Button>
                </div>
            )}
        </li>
    );
}

/** Which monitors, such as "Tag: acme · 37 monitors". */
function describeCoverage(window: MaintenanceWindowSummary): string {
    if (window.all_monitors) {
        return t('maintenance.allMonitors');
    }

    const chosen = window.monitors.join(', ');

    if (window.selector === null) {
        return chosen;
    }

    const count =
        window.covered === 1
            ? t('maintenance.monitors.one')
            : window.covered !== null && t('maintenance.monitors.other', { count: window.covered });

    return [formatSelector(window.selector), chosen && t('maintenance.alsoCovers', { monitors: chosen }), count]
        .filter(Boolean)
        .join(' · ');
}

/** The work is done before the window is over: end it now, so its monitors are watched again. */
function FinishButton({ window }: { window: MaintenanceWindowSummary }) {
    const [confirming, setConfirming] = useState(false);

    return (
        <>
            <Button size="sm" onClick={() => setConfirming(true)}>
                <Check /> {t('maintenance.finish')}
            </Button>
            <AlertDialog open={confirming} onOpenChange={setConfirming}>
                <AlertDialogContent>
                    <AlertDialogHeader>
                        <AlertDialogTitle>
                            {t('maintenance.finishConfirm.title', { name: window.title })}
                        </AlertDialogTitle>
                        <AlertDialogDescription>
                            {t(
                                window.recurrence
                                    ? 'maintenance.finishConfirm.recurring'
                                    : 'maintenance.finishConfirm.once',
                            )}
                        </AlertDialogDescription>
                    </AlertDialogHeader>
                    <AlertDialogFooter>
                        <AlertDialogCancel>{t('maintenance.finishConfirm.cancel')}</AlertDialogCancel>
                        <AlertDialogAction
                            variant="default"
                            onClick={() =>
                                router.post(`/maintenance/${window.id}/completion`, {}, { preserveScroll: true })
                            }
                        >
                            {t('maintenance.finishConfirm.confirm')}
                        </AlertDialogAction>
                    </AlertDialogFooter>
                </AlertDialogContent>
            </AlertDialog>
        </>
    );
}
