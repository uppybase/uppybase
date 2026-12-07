import { Head, Link, router } from '@inertiajs/react';
import { CalendarRange, CircleCheck, Activity } from 'lucide-react';
import type { ReactNode } from 'react';

import { FilterMenu, inPlace } from '@/components/monitor-filters';
import { Segmented } from '@/components/segmented';
import { StatusDot } from '@/components/status-dot';
import { useLive } from '@/hooks/use-live';
import { AppLayout } from '@/layouts/app-layout';
import { formatDateTime, formatSpan } from '@/lib/format';
import { t } from '@/lib/i18n';
import type { IncidentSummary } from '@/types';

type Period = '7d' | '30d' | '90d';

interface Props {
    incidents: IncidentSummary[];
    /** Whether only unresolved incidents are listed. */
    open: boolean;
    openCount: number;
    /** Every monitor, to narrow the list to one. */
    monitors: { id: string; name: string }[];
    monitor: string | null;
    period: Period | null;
}

interface Filters {
    open: boolean;
    monitor: string | null;
    period: Period | null;
}

/** The list narrowed to these filters; they live in the URL so reloads and polling keep them. */
function incidentsHref({ open, monitor, period }: Filters): string {
    const params = new URLSearchParams();

    if (open) {
        params.set('open', '1');
    }

    if (monitor) {
        params.set('monitor', monitor);
    }

    if (period) {
        params.set('period', period);
    }

    const query = params.toString();

    return query === '' ? '/incidents' : `/incidents?${query}`;
}

/** The server lists at most this many. */
const LISTED = 100;

const columns = 'grid items-center gap-x-6 md:grid-cols-[minmax(0,1fr)_minmax(0,1.4fr)_11rem_6rem]';

export default function Index({ incidents, open, openCount, monitors, monitor, period }: Props) {
    useLive(['incidents', 'openCount']);

    const active: Filters = { open, monitor, period };
    const periods = (['7d', '30d', '90d'] as const).map((value) => ({
        value,
        label: t(`incidents.periods.${value}`),
    }));

    const filters = [
        { value: 'all', label: t('incidents.all') },
        { value: 'open', label: `${t('incidents.open')} · ${openCount}` },
    ] as const;

    return (
        <>
            <Head title={t('incidents.title')} />

            <div className="flex flex-wrap items-center justify-between gap-4">
                <div>
                    <h1 className="text-2xl font-semibold tracking-tight">{t('incidents.title')}</h1>
                    <p className="mt-1 text-sm text-muted-foreground">{t('incidents.description')}</p>
                </div>
                <Segmented
                    label={t('incidents.filter')}
                    value={open ? 'open' : 'all'}
                    options={filters}
                    onChange={(next) =>
                        router.visit(incidentsHref({ ...active, open: next === 'open' }), { ...inPlace, replace: true })
                    }
                />
            </div>

            {monitors.length > 0 && (
                <nav aria-label={t('incidents.filters.label')} className="mt-4 flex flex-wrap items-center gap-1.5">
                    <FilterMenu
                        icon={Activity}
                        label={t('incidents.filters.monitor')}
                        allLabel={t('incidents.filters.allMonitors')}
                        options={monitors.map(({ id, name }) => ({ value: id, label: name }))}
                        value={monitor}
                        hrefFor={(next) => incidentsHref({ ...active, monitor: next })}
                    />
                    <FilterMenu
                        icon={CalendarRange}
                        label={t('incidents.filters.period')}
                        allLabel={t('incidents.filters.allTime')}
                        options={periods}
                        value={period}
                        hrefFor={(next) => incidentsHref({ ...active, period: next as Period | null })}
                    />
                </nav>
            )}

            {incidents.length === 0 ? (
                <div className="mt-6 flex flex-col items-center gap-3 rounded-xl border border-dashed px-6 py-20 text-center">
                    <span className="flex size-10 items-center justify-center rounded-full bg-status-up/15 text-status-up">
                        <CircleCheck className="size-5" />
                    </span>
                    <h2 className="font-medium">{t('incidents.empty.title')}</h2>
                    <p className="max-w-sm text-sm text-muted-foreground">
                        {t(open ? 'incidents.empty.open' : 'incidents.empty.description')}
                    </p>
                </div>
            ) : (
                <div className="mt-6 rounded-xl border bg-card">
                    <div
                        className={`${columns} border-b px-5 py-2.5 text-xs font-medium tracking-wide text-subtle uppercase max-md:hidden`}
                    >
                        <span>{t('incidents.columns.monitor')}</span>
                        <span>{t('incidents.columns.cause')}</span>
                        <span>{t('incidents.columns.started')}</span>
                        <span className="text-right">{t('incidents.columns.duration')}</span>
                    </div>
                    <ul className="divide-y">
                        {incidents.map((incident) => (
                            <li
                                key={incident.id}
                                className={`${columns} relative gap-y-1 px-5 py-3.5 text-sm transition-colors hover:bg-surface-raised/50`}
                            >
                                <div className="flex min-w-0 items-center gap-3">
                                    <StatusDot status={incident.resolved_at ? 'paused' : 'down'} still />
                                    {/* The whole row opens the incident; the link's own text names it for screen readers. */}
                                    <Link
                                        href={`/incidents/${incident.id}`}
                                        className="truncate font-medium outline-none after:absolute after:inset-0 focus-visible:underline"
                                    >
                                        {incident.monitor.name}
                                    </Link>
                                </div>
                                <span className="truncate text-muted-foreground">
                                    {incident.cause ?? t('incidents.unknown')}
                                </span>
                                <time
                                    dateTime={incident.started_at}
                                    className="font-mono text-xs text-muted-foreground"
                                >
                                    {formatDateTime(incident.started_at)}
                                </time>
                                <span className="font-mono text-xs md:text-right">
                                    {incident.resolved_at ? (
                                        formatSpan(incident.started_at, incident.resolved_at)
                                    ) : (
                                        <span className="rounded-full border border-status-down/40 px-1.5 py-0.5 font-sans text-[11px] whitespace-nowrap text-status-down">
                                            {t('incidents.ongoingFor', {
                                                duration: formatSpan(incident.started_at, new Date().toISOString()),
                                            })}
                                        </span>
                                    )}
                                </span>
                            </li>
                        ))}
                    </ul>
                    {incidents.length >= LISTED && (
                        <p className="border-t px-5 py-2.5 text-xs text-subtle">
                            {t('incidents.latest', { count: incidents.length })}
                        </p>
                    )}
                </div>
            )}
        </>
    );
}

Index.layout = (page: ReactNode) => <AppLayout>{page}</AppLayout>;
