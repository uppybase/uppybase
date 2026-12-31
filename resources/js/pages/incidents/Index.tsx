import { Time } from '@/components/time';
import { EmptyState } from '@/components/empty-state';
import { Head, Link, router } from '@inertiajs/react';
import { Activity, Boxes, CalendarRange, CircleCheck, Download, FolderClosed, Layers, Tag } from 'lucide-react';
import type { ReactNode } from 'react';

import { activePill, FilterMenu, inPlace, pill } from '@/components/monitor-filters';
import { MonitorSearchMenu } from '@/components/search-menu';
import { Segmented } from '@/components/segmented';
import { StatusDot } from '@/components/status-dot';
import { useLive } from '@/hooks/use-live';
import { AppLayout } from '@/layouts/app-layout';
import { formatSpan } from '@/lib/format';
import { t } from '@/lib/i18n';
import { cn } from '@/lib/utils';
import type { IncidentSummary } from '@/types';

type Period = '7d' | '30d' | '90d';

/** A service incident also names the monitors that went down with it. */
type ListedIncident = IncidentSummary & { monitors: string[] };

interface Props {
    incidents: ListedIncident[];
    /** Whether only unresolved incidents are listed. */
    open: boolean;
    openCount: number;
    hasMonitors: boolean;
    /** The one monitor the list is narrowed to; without a name when it no longer exists. */
    monitor: { id: string; name: string | null } | null;
    groups: string[];
    group: string | null;
    tags: string[];
    tag: string | null;
    environments: string[];
    environment: string | null;
    period: Period | null;
    /** How many incidents the filters leave, listed or not. */
    total: number;
    /** How many to ask for to see the next lot; null when everything is listed or the list is at its longest. */
    more: number | null;
}

interface Filters {
    open: boolean;
    monitor: string | null;
    group: string | null;
    tag: string | null;
    environment: string | null;
    period: Period | null;
}

/** The list narrowed to these filters; they live in the URL so reloads and polling keep them. */
function incidentsHref({ open, ...filters }: Filters, path = '/incidents', shown?: number): string {
    const params = new URLSearchParams();

    if (open) {
        params.set('open', '1');
    }

    for (const [key, value] of Object.entries(filters)) {
        if (value) {
            params.set(key, value);
        }
    }

    if (shown) {
        params.set('shown', String(shown));
    }

    const query = params.toString();

    return query === '' ? path : `${path}?${query}`;
}

const columns = 'grid items-center gap-x-6 md:grid-cols-[minmax(0,1fr)_minmax(0,1.4fr)_11rem_6rem]';

export default function Index({
    incidents,
    open,
    openCount,
    hasMonitors,
    monitor,
    groups,
    group,
    tags,
    tag,
    environments,
    environment,
    period,
    total,
    more,
}: Props) {
    useLive(['incidents', 'openCount', 'total', 'more']);

    const active: Filters = { open, monitor: monitor?.id ?? null, group, tag, environment, period };
    const isNarrowed = Boolean(monitor || group || tag || environment || period);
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

            {hasMonitors && (
                <nav aria-label={t('incidents.filters.label')} className="mt-4 flex flex-wrap items-center gap-1.5">
                    <MonitorSearchMenu
                        icon={Activity}
                        label={t('incidents.filters.monitor')}
                        allLabel={t('incidents.filters.allMonitors')}
                        current={
                            monitor
                                ? { value: monitor.id, label: monitor.name ?? t('incidents.unknownMonitor') }
                                : undefined
                        }
                        triggerClassName={cn(pill, monitor && activePill)}
                        onChoose={(next) => router.visit(incidentsHref({ ...active, monitor: next }), inPlace)}
                    />
                    {groups.length > 0 && (
                        <FilterMenu
                            icon={FolderClosed}
                            label={t('monitors.filters.group')}
                            allLabel={t('monitors.filters.allGroups')}
                            options={groups.map((name) => ({ value: name, label: name }))}
                            value={group}
                            hrefFor={(next) => incidentsHref({ ...active, group: next })}
                        />
                    )}
                    {tags.length > 0 && (
                        <FilterMenu
                            icon={Tag}
                            label={t('incidents.filters.tag')}
                            allLabel={t('incidents.filters.allTags')}
                            options={tags.map((name) => ({ value: name, label: name }))}
                            value={tag}
                            hrefFor={(next) => incidentsHref({ ...active, tag: next })}
                        />
                    )}
                    {environments.length > 0 && (
                        <FilterMenu
                            icon={Layers}
                            label={t('monitors.filters.environment')}
                            allLabel={t('monitors.filters.allEnvironments')}
                            options={environments.map((name) => ({ value: name, label: name }))}
                            value={environment}
                            hrefFor={(next) => incidentsHref({ ...active, environment: next })}
                        />
                    )}
                    <FilterMenu
                        icon={CalendarRange}
                        label={t('incidents.filters.period')}
                        allLabel={t('incidents.filters.allTime')}
                        options={periods}
                        value={period}
                        hrefFor={(next) => incidentsHref({ ...active, period: next as Period | null })}
                    />
                    {isNarrowed && (
                        <Link
                            href={open ? '/incidents?open=1' : '/incidents'}
                            {...inPlace}
                            className="ml-1 rounded-sm text-xs text-muted-foreground underline-offset-4 outline-none hover:text-foreground hover:underline focus-visible:ring-[3px] focus-visible:ring-ring/50"
                        >
                            {t('incidents.filters.clear')}
                        </Link>
                    )}
                    {incidents.length > 0 && (
                        // A file, so a plain link: Inertia would try to render the response as a page.
                        <a
                            href={incidentsHref(active, '/incidents/export')}
                            download
                            className="ml-auto flex h-8 items-center gap-1.5 rounded-md border bg-background px-3 text-xs font-medium text-muted-foreground transition-colors outline-none hover:text-foreground focus-visible:ring-[3px] focus-visible:ring-ring/50"
                        >
                            <Download className="size-3.5" />
                            {t('incidents.download')}
                        </a>
                    )}
                </nav>
            )}

            {incidents.length === 0 ? (
                <EmptyState
                    className="mt-6"
                    icon={CircleCheck}
                    tone="up"
                    title={t('incidents.empty.title')}
                    description={t(
                        isNarrowed
                            ? 'incidents.empty.filtered'
                            : open
                              ? 'incidents.empty.open'
                              : 'incidents.empty.description',
                    )}
                />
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
                                    <StatusDot
                                        status={incident.resolved_at ? 'paused' : (incident.reported_as ?? 'down')}
                                        still
                                    />
                                    {/* The whole row opens the incident; the link's own text names it for screen readers. */}
                                    <Link
                                        href={`/incidents/${incident.id}`}
                                        className="truncate font-medium outline-none after:absolute after:inset-0 focus-visible:underline"
                                    >
                                        {incident.monitor?.name ?? incident.service?.name ?? t('incidents.unknown')}
                                    </Link>
                                    {incident.service && <ServiceMark />}
                                </div>
                                <span className="grid min-w-0 text-muted-foreground">
                                    <span className="truncate">{incident.cause ?? t('incidents.unknown')}</span>
                                    {incident.reported_as && (
                                        <span className="truncate text-xs text-subtle">
                                            {t(`incidents.reportedAs.${incident.reported_as}`)}
                                        </span>
                                    )}
                                    {incident.monitors.length > 0 && (
                                        <span className="truncate text-xs text-subtle">
                                            {t('incidents.includes', { monitors: incident.monitors.join(', ') })}
                                        </span>
                                    )}
                                </span>
                                <Time value={incident.started_at} className="font-mono text-xs text-muted-foreground" />
                                <span className="font-mono text-xs md:text-right">
                                    {incident.resolved_at ? (
                                        formatSpan(incident.started_at, incident.resolved_at)
                                    ) : (
                                        <span
                                            className={cn(
                                                'rounded-full border px-1.5 py-0.5 font-sans text-[11px] whitespace-nowrap',
                                                incident.reported_as === 'degraded'
                                                    ? 'border-status-degraded/40 text-status-degraded'
                                                    : 'border-status-down/40 text-status-down',
                                            )}
                                        >
                                            {t('incidents.ongoingFor', {
                                                duration: formatSpan(incident.started_at, new Date().toISOString()),
                                            })}
                                        </span>
                                    )}
                                </span>
                            </li>
                        ))}
                    </ul>
                    {total > incidents.length && (
                        <p className="flex flex-wrap items-center gap-x-3 gap-y-1 border-t px-5 py-2.5 text-xs text-subtle">
                            {t('incidents.latest', { count: incidents.length, total })}
                            {more ? (
                                <Link
                                    href={incidentsHref(active, '/incidents', more)}
                                    {...inPlace}
                                    replace
                                    className="font-medium text-foreground hover:underline"
                                >
                                    {t('incidents.showMore')}
                                </Link>
                            ) : (
                                t('incidents.restInDownload')
                            )}
                        </p>
                    )}
                </div>
            )}
        </>
    );
}

/** Tells a service apart from a monitor by the same name. */
function ServiceMark() {
    return (
        <span className="inline-flex shrink-0 items-center gap-1 text-xs text-subtle">
            <Boxes className="size-3.5" aria-hidden="true" /> {t('incidents.service')}
        </span>
    );
}

Index.layout = (page: ReactNode) => <AppLayout>{page}</AppLayout>;
