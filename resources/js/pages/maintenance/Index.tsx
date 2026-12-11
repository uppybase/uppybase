import { EmptyState } from '@/components/empty-state';
import { Head, Link } from '@inertiajs/react';
import { Plus, Wrench } from 'lucide-react';
import type { ReactNode } from 'react';

import { Button } from '@/components/ui/button';
import { useIsAdmin } from '@/hooks/use-is-admin';
import { AppLayout } from '@/layouts/app-layout';
import { t } from '@/lib/i18n';
import { formatSchedule, formatWindow } from '@/lib/maintenance';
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
                <span className="text-xs text-subtle">
                    {window.all_monitors ? t('maintenance.allMonitors') : window.monitors.join(', ')}
                </span>
                {window.description && <p className="text-sm text-muted-foreground">{window.description}</p>}
            </div>
            {isAdmin && (
                <Button variant="outline" size="sm" asChild>
                    <Link href={`/maintenance/${window.id}/edit`}>{t('maintenance.edit')}</Link>
                </Button>
            )}
        </li>
    );
}
