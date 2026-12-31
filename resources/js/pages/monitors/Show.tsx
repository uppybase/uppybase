import { Time } from '@/components/time';
import { Head, Link, router } from '@inertiajs/react';
import {
    ArrowRight,
    ChevronLeft,
    CircleCheck,
    Clock,
    Copy,
    ExternalLink,
    Boxes,
    FolderClosed,
    Loader,
    MoreHorizontal,
    Pause,
    Pencil,
    Play,
    RefreshCw,
    Trash2,
    TriangleAlert,
    Wrench,
    X,
} from 'lucide-react';
import { useState, type ReactNode } from 'react';

import { bucketLength } from '@/components/bucket-summary';
import { CheckList, PhaseBar, phases } from '@/components/check-list';
import { EnvironmentLabel } from '@/components/environment-label';
import { ManagedByBadge } from '@/components/managed-by';
import { DeleteMonitorDialog, checkNow, duplicateHref, togglePause, visitUrl } from '@/components/monitor-actions';
import { ResponseChart } from '@/components/response-chart';
import { logActor, LogSentence } from '@/components/log-entry';
import { Segmented } from '@/components/segmented';
import { Stat } from '@/components/stat';
import { StatusDot, displayStatus, statusLabel } from '@/components/status-dot';
import { TagList } from '@/components/tag-chip';
import { Button } from '@/components/ui/button';
import {
    DropdownMenu,
    DropdownMenuContent,
    DropdownMenuItem,
    DropdownMenuSeparator,
    DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import { WithTooltip } from '@/components/ui/tooltip';
import { UptimeBar } from '@/components/uptime-bar';
import { useArrivals } from '@/hooks/use-arrivals';
import { useIsAdmin } from '@/hooks/use-is-admin';
import { useLive } from '@/hooks/use-live';
import { AppLayout } from '@/layouts/app-layout';
import {
    formatCount,
    formatDateTime,
    formatDuration,
    formatInterval,
    formatSpan,
    formatPeriod,
    formatUptime,
} from '@/lib/format';
import { t } from '@/lib/i18n';
import { formatMoment, formatSchedule } from '@/lib/maintenance';
import { cn } from '@/lib/utils';
import type {
    Bucket,
    CheckResult,
    Incident,
    LogEntry,
    ManagedBy,
    MonitorSettings,
    MonitorSummary,
    PushSettings,
    Range,
    SelectedBucket,
    Timings,
} from '@/types';
import type { MonitorMaintenance } from '@/types/maintenance';
import { channelIcons } from '@/components/channel-icon';
import type { ChannelKind } from '@/types';

interface Props {
    monitor: MonitorSummary;
    managedBy: ManagedBy | null;
    range: Range;
    results: CheckResult[];
    /** The bucket picked in the chart and its checks; null while nothing is picked. */
    selected: SelectedBucket | null;
    /** Percentiles and average connection steps over the chosen period. */
    timings: Timings;
    incidents: Incident[];
    settings: MonitorSettings;
    maintenance: MonitorMaintenance[];
    /** The latest log entries about the monitor; null for viewers, who cannot open the log. */
    /** Who hears of it when the monitor goes down. */
    alerting: Alerting;
    activity: LogEntry[] | null;
}

const ranges = (['24h', '7d', '30d'] as const).map((value) => ({ value, label: t(`monitors.show.range.${value}`) }));

/** The server sends at most this many checks of a selected bucket. */
const SELECTED_LIMIT = 200;

export default function Show({
    monitor,
    managedBy,
    range,
    results,
    selected,
    timings,
    incidents,
    settings,
    maintenance,
    alerting,
    activity,
}: Props) {
    useLive(['monitor', 'settings', 'results', 'selected', 'timings', 'incidents', 'maintenance', 'activity']);

    const [hovered, setHovered] = useState<number | null>(null);
    const [isDeleting, setIsDeleting] = useState(false);
    const isAdmin = useIsAdmin();
    const isArrival = useArrivals(results.map((result) => result.id));
    const status = displayStatus(monitor);
    const ongoing = incidents.find((incident) => incident.resolved_at === null);
    const uptime = formatUptime(monitor.uptime);
    const url = `/monitors/${monitor.id}`;
    const isPush = monitor.kind === 'push';
    const timeLabel = t(isPush ? 'monitors.show.runTime' : 'monitors.show.responseTime');

    const length = bucketLength(monitor.buckets);
    const pinned = pinnedBuckets(monitor.buckets, selected, length);
    // A stretch of the chart brings its own list of checks, so the recent ones step aside until it is cleared.
    const hasStretch = pinned !== null && pinned[1] > pinned[0];
    const active = hovered === null ? null : monitor.buckets[hovered];
    const isInActiveBucket = (result: CheckResult) => {
        const time = new Date(result.checked_at).getTime() / 1000;

        return active !== null && time >= active.starts_at && time < active.starts_at + length;
    };

    // The selection lives in the URL, so polling keeps it and a reload comes back to it.
    function select(next: [number, number] | null) {
        const moments = next
            ? {
                  at: monitor.buckets[next[0]].starts_at,
                  ...(next[1] > next[0] ? { to: monitor.buckets[next[1]].starts_at } : {}),
              }
            : {};

        router.get(
            url,
            { range, ...moments },
            { preserveScroll: true, preserveState: true, replace: true, only: ['selected'] },
        );
    }

    // One click picks a moment, a second one stretches the pick to there, and a third starts over.
    function pick(index: number) {
        if (pinned === null || pinned[0] !== pinned[1]) {
            select([index, index]);
        } else if (index === pinned[0]) {
            select(null);
        } else {
            select([Math.min(index, pinned[0]), Math.max(index, pinned[0])]);
        }
    }

    return (
        <>
            <Head title={monitor.name} />

            <Link
                href="/monitors"
                className="inline-flex items-center gap-1 text-sm text-muted-foreground transition-colors hover:text-foreground"
            >
                <ChevronLeft className="size-4" /> {t('monitors.back')}
            </Link>

            <div className="mt-2 flex flex-wrap items-start justify-between gap-4">
                <div className="min-w-0">
                    <h1 className="flex items-center gap-3 text-2xl font-semibold tracking-tight">
                        <StatusDot status={status} className="size-3" />
                        <span className="truncate" style={{ viewTransitionName: `monitor-${monitor.id}` }}>
                            {monitor.name}
                        </span>
                        {monitor.environment && (
                            <EnvironmentLabel
                                name={monitor.environment.name}
                                color={monitor.environment.color}
                                className="min-w-10 shrink-[99]"
                            />
                        )}
                    </h1>
                    <p className="mt-1 flex min-w-0 flex-wrap items-center gap-x-1.5 gap-y-1 font-mono text-sm text-muted-foreground sm:flex-nowrap">
                        {monitor.service && (
                            <>
                                <Link
                                    href={`/services/${monitor.service.id}`}
                                    aria-label={t('monitors.service.show', { name: monitor.service.name })}
                                    className="flex max-w-[45%] min-w-0 shrink-0 items-center gap-1 rounded-sm font-sans text-foreground outline-none hover:underline focus-visible:ring-[3px] focus-visible:ring-ring/50"
                                >
                                    <Boxes className="size-3.5 shrink-0 text-muted-foreground" />
                                    <span className="truncate">{monitor.service.name}</span>
                                </Link>
                                <span aria-hidden className="text-subtle">
                                    ·
                                </span>
                            </>
                        )}
                        {monitor.group && (
                            <>
                                <Link
                                    href={`/groups/${monitor.group.id}`}
                                    aria-label={t('monitors.group.openNamed', { name: monitor.group.name })}
                                    className="flex max-w-[45%] min-w-0 shrink-0 items-center gap-1 rounded-sm font-sans text-foreground outline-none hover:underline focus-visible:ring-[3px] focus-visible:ring-ring/50"
                                >
                                    <FolderClosed className="size-3.5 shrink-0 text-muted-foreground" />
                                    <span className="truncate">{monitor.group.name}</span>
                                </Link>
                                <span aria-hidden className="text-subtle max-sm:hidden">
                                    ·
                                </span>
                            </>
                        )}
                        {(monitor.kind !== 'http' || !monitor.target) && (
                            <span className="text-subtle">{t(`monitors.kind.${monitor.kind}`)}</span>
                        )}
                        <Target monitor={monitor} />
                    </p>
                    <ManagedByBadge managedBy={managedBy} className="mt-2" />
                    <TagList tags={monitor.tags} className="mt-2" />
                </div>
                {isAdmin && (
                    <div className="flex flex-wrap items-center gap-2">
                        {monitor.kind !== 'push' && (
                            <Button
                                variant="outline"
                                size="sm"
                                disabled={monitor.paused}
                                onClick={() => checkNow(monitor)}
                            >
                                <RefreshCw /> {t('monitors.show.checkNow')}
                            </Button>
                        )}
                        <Button variant="outline" size="sm" onClick={() => togglePause(monitor)}>
                            {monitor.paused ? <Play /> : <Pause />}
                            {t(monitor.paused ? 'monitors.show.resume' : 'monitors.show.pause')}
                        </Button>
                        <DropdownMenu>
                            <WithTooltip label={t('monitors.show.more')}>
                                <DropdownMenuTrigger asChild>
                                    <Button variant="outline" size="icon-sm" aria-label={t('monitors.show.more')}>
                                        <MoreHorizontal />
                                    </Button>
                                </DropdownMenuTrigger>
                            </WithTooltip>
                            <DropdownMenuContent align="end" className="min-w-40">
                                <DropdownMenuItem onSelect={() => router.visit(`${url}/edit`)}>
                                    <Pencil /> {t('monitors.show.edit')}
                                </DropdownMenuItem>
                                <DropdownMenuItem onSelect={() => router.visit(duplicateHref(monitor))}>
                                    <Copy /> {t('monitors.show.duplicate')}
                                </DropdownMenuItem>
                                <DropdownMenuSeparator />
                                <DropdownMenuItem variant="destructive" onSelect={() => setIsDeleting(true)}>
                                    <Trash2 /> {t('monitors.show.delete')}
                                </DropdownMenuItem>
                            </DropdownMenuContent>
                        </DropdownMenu>
                        <DeleteMonitorDialog
                            monitor={{ ...monitor, managed_by: managedBy }}
                            open={isDeleting}
                            onOpenChange={setIsDeleting}
                        />
                    </div>
                )}
            </div>

            {status === 'down' && ongoing && <Outage incident={ongoing} />}

            {maintenance.length > 0 && <PlannedMaintenance windows={maintenance} />}

            {settings.push && !monitor.paused && <Expected push={settings.push} />}

            <dl className="mt-6 grid grid-cols-2 gap-3 lg:grid-cols-4">
                <Stat
                    label={t('monitors.show.status')}
                    value={statusLabel(status)}
                    detail={
                        monitor.status_changed_at ? (
                            <Time value={monitor.status_changed_at} format="relative">
                                {(time) => t('monitors.show.since', { time })}
                            </Time>
                        ) : undefined
                    }
                />
                <Stat label={t('monitors.show.uptime')} value={uptime} />
                <Stat
                    label={t(isPush ? 'monitors.show.averageRun' : 'monitors.show.response')}
                    value={formatDuration(monitor.avg_response_ms)}
                    detail={
                        timings.p95_ms === null
                            ? undefined
                            : t('monitors.show.p95', { duration: formatDuration(timings.p95_ms) })
                    }
                />
                <Stat
                    label={t('monitors.show.checks')}
                    value={formatCount(monitor.checks)}
                    detail={
                        monitor.failures > 0
                            ? t('monitors.show.failed', { count: formatCount(monitor.failures) })
                            : undefined
                    }
                />
            </dl>

            <section className="mt-3 rounded-xl border bg-card">
                <div className="p-5">
                    <div className="flex items-center justify-between gap-4">
                        <h2 className="text-sm font-semibold">{timeLabel}</h2>
                        <Segmented<Range>
                            label={t('monitors.show.range.label')}
                            value={range}
                            options={ranges}
                            onChange={(next) =>
                                router.get(
                                    url,
                                    { range: next },
                                    { preserveScroll: true, preserveState: true, replace: true },
                                )
                            }
                        />
                    </div>

                    <div className="mt-4">
                        <ResponseChart
                            buckets={monitor.buckets}
                            label={timeLabel}
                            hovered={hovered}
                            onHover={setHovered}
                            selected={pinned}
                            onSelect={pick}
                            threshold={isPush ? null : monitor.degraded_after_ms}
                            connected={isPush}
                            empty={isPush ? t('monitors.show.noRunTimes') : undefined}
                        />
                        <UptimeBar
                            buckets={monitor.buckets}
                            label={t('monitors.bar.label', { uptime })}
                            hovered={hovered}
                            onHover={setHovered}
                            selected={pinned}
                            onSelect={pick}
                            className="mt-2"
                        />
                    </div>
                </div>

                {selected && pinned !== null ? (
                    <Selection
                        // A new pick replays the entrance, so the eye catches that the panel changed.
                        key={`${selected.starts_at}-${selected.ends_at}`}
                        selected={selected}
                        buckets={monitor.buckets.slice(pinned[0], pinned[1] + 1)}
                        isStretch={hasStretch}
                        isPush={isPush}
                        onClear={() => select(null)}
                    />
                ) : (
                    <p className="border-t px-5 py-3 text-xs text-subtle">{t('monitors.show.selection.hint')}</p>
                )}
            </section>

            <div
                className={cn(
                    'mt-3 grid grid-cols-1 items-start gap-3',
                    !hasStretch && 'lg:grid-cols-[minmax(0,1fr)_20rem]',
                )}
            >
                <section hidden={hasStretch} className="rounded-xl border bg-card">
                    <div className="flex items-baseline justify-between gap-4 border-b px-5 py-3">
                        <h2 className="text-sm font-semibold">{t('monitors.show.recent')}</h2>
                        {results.length > 0 && (
                            <span className="text-xs text-subtle">
                                {t('monitors.show.latest', { count: results.length })}
                            </span>
                        )}
                    </div>
                    {results.length === 0 ? (
                        <p className="px-5 py-10 text-center text-sm text-muted-foreground">
                            {t('monitors.show.noResults')}
                        </p>
                    ) : (
                        <CheckList
                            results={results}
                            isPush={isPush}
                            collapseRepeats
                            rowClassName={(result) =>
                                cn(
                                    isArrival(result.id) && 'motion-safe:animate-arrive',
                                    isInActiveBucket(result) && 'bg-brand-soft',
                                )
                            }
                        />
                    )}
                </section>

                <aside className={cn('grid grid-cols-1 items-start gap-3', hasStretch && 'md:grid-cols-2')}>
                    <Timing timings={timings} />
                    <Incidents incidents={incidents} />
                    <AlertingCard alerting={alerting} isAdmin={isAdmin} />
                    {activity && <Activity monitor={monitor} entries={activity} />}
                    <Details monitor={monitor} settings={settings} />
                </aside>
            </div>
        </>
    );
}

Show.layout = (page: ReactNode) => <AppLayout>{page}</AppLayout>;

function Target({ monitor }: { monitor: MonitorSummary }) {
    const site = visitUrl(monitor);

    if (!monitor.target) {
        return null;
    }

    if (!site) {
        return <span className="truncate">{monitor.target}</span>;
    }

    return (
        <a
            href={site}
            target="_blank"
            rel="noreferrer noopener"
            className="group/target flex min-w-0 items-center gap-1 rounded-sm outline-none hover:text-foreground focus-visible:ring-[3px] focus-visible:ring-ring/50"
        >
            <span className="truncate">{monitor.target}</span>
            <ExternalLink className="size-3 shrink-0 opacity-0 transition-opacity group-hover/target:opacity-100 group-focus-visible/target:opacity-100" />
        </a>
    );
}

/** What the picked bucket holds, right under the chart so nobody has to scroll to the list for it. */
function Selection({
    selected,
    buckets,
    isStretch,
    isPush,
    onClear,
}: {
    selected: SelectedBucket;
    buckets: Bucket[];
    /** More than one bucket: the list then stands in for the recent checks and gets their room. */
    isStretch: boolean;
    isPush: boolean;
    onClear: () => void;
}) {
    const bucket = combine(buckets);
    const { results } = selected;

    return (
        <div className="animate-in border-t duration-200 fade-in slide-in-from-top-1 motion-reduce:animate-none">
            <div className="flex flex-wrap items-center gap-x-6 gap-y-2 bg-brand-soft/50 px-5 py-3">
                <div className="grid gap-0.5">
                    <span className="text-xs font-medium tracking-wide text-subtle uppercase">
                        {t('monitors.show.selection.title')}
                    </span>
                    <span className="font-mono text-sm font-medium">
                        {formatPeriod(selected.starts_at, selected.ends_at)}
                    </span>
                </div>
                <dl className="flex flex-1 flex-wrap items-center gap-x-6 gap-y-1">
                    <Figure label={t('monitors.show.selection.checks')} value={formatCount(bucket.checks)} />
                    <Figure
                        label={t('monitors.show.selection.failed')}
                        value={formatCount(bucket.failures)}
                        className={bucket.failures > 0 ? 'text-status-down' : undefined}
                    />
                    <Figure
                        label={t('monitors.show.selection.average')}
                        value={formatDuration(bucket.avg_response_ms)}
                    />
                    <Figure
                        label={t('monitors.show.selection.fastest')}
                        value={formatDuration(bucket.min_response_ms)}
                    />
                    <Figure
                        label={t('monitors.show.selection.slowest')}
                        value={formatDuration(bucket.max_response_ms)}
                    />
                </dl>
                {!isStretch && (
                    <p className="text-xs text-subtle max-lg:hidden">{t('monitors.show.selection.extend')}</p>
                )}
                <Button variant="ghost" size="sm" onClick={onClear}>
                    <X /> {t('monitors.show.selection.clear')}
                </Button>
            </div>

            {results.length === 0 ? (
                <p className="border-t px-5 py-6 text-center text-sm text-muted-foreground">
                    {t(bucket.checks === 0 ? 'monitors.show.selection.none' : 'monitors.show.selection.pruned')}
                </p>
            ) : (
                <div className={cn('isolate overflow-y-auto border-t', isStretch ? 'max-h-[36rem]' : 'max-h-72')}>
                    <CheckList results={results} isScrolling isPush={isPush} />
                    {results.length >= SELECTED_LIMIT && bucket.checks > results.length && (
                        <p className="border-t px-5 py-2.5 text-xs text-subtle">
                            {t('monitors.show.selection.capped', { count: results.length })}
                        </p>
                    )}
                </div>
            )}
        </div>
    );
}

/** The buckets the selection covers, by position; null while nothing is picked or the pick slid out of the chart. */
function pinnedBuckets(buckets: Bucket[], selected: SelectedBucket | null, length: number): [number, number] | null {
    if (!selected) {
        return null;
    }

    const first = buckets.findIndex((bucket) => bucket.starts_at === selected.starts_at);
    const last = buckets.findIndex((bucket) => bucket.starts_at + length === selected.ends_at);

    return first === -1 || last < first ? null : [first, last];
}

/** Several buckets read as one. The average weighs each bucket by its checks that answered. */
function combine(buckets: Bucket[]): Bucket {
    const timed = buckets.filter((bucket) => bucket.avg_response_ms !== null);
    const weight = (bucket: Bucket) => Math.max(1, bucket.checks - bucket.failures);
    const total = timed.reduce((sum, bucket) => sum + weight(bucket), 0);
    const known = (values: (number | null)[]) => values.filter((value) => value !== null);
    const fastest = known(buckets.map((bucket) => bucket.min_response_ms));
    const slowest = known(buckets.map((bucket) => bucket.max_response_ms));

    return {
        starts_at: buckets[0].starts_at,
        checks: buckets.reduce((sum, bucket) => sum + bucket.checks, 0),
        failures: buckets.reduce((sum, bucket) => sum + bucket.failures, 0),
        avg_response_ms:
            total > 0
                ? Math.round(
                      timed.reduce((sum, bucket) => sum + (bucket.avg_response_ms ?? 0) * weight(bucket), 0) / total,
                  )
                : null,
        min_response_ms: fastest.length > 0 ? Math.min(...fastest) : null,
        max_response_ms: slowest.length > 0 ? Math.max(...slowest) : null,
    };
}

function Figure({ label, value, className }: { label: string; value: string; className?: string }) {
    return (
        <div className="grid gap-0.5">
            <dt className="text-xs text-muted-foreground">{label}</dt>
            <dd className={cn('font-mono text-sm tabular-nums', className)}>{value}</dd>
        </div>
    );
}

/** Where the time of a check goes on average, and how the slower checks compare with the typical one. */
function Timing({ timings }: { timings: Timings }) {
    if (timings.p50_ms === null) {
        return null;
    }

    const steps = { ...timings, response_time_ms: timings.request_ms };
    const long = {
        dns_ms: t('monitors.timing.dnsLong'),
        connect_ms: t('monitors.timing.connectLong'),
        tls_ms: t('monitors.timing.tlsLong'),
        response_time_ms: t('monitors.timing.requestLong'),
    };
    const measured = phases.filter((phase) => steps[phase.key] !== null);
    const hasSteps = measured.length > 1;

    return (
        <section className="rounded-xl border bg-card">
            <h2 className="border-b px-5 py-3 text-sm font-semibold">{t('monitors.timing.title')}</h2>
            <div className="grid gap-4 px-5 py-4 text-sm">
                {hasSteps && (
                    <>
                        <PhaseBar
                            result={steps}
                            slowest={measured.reduce((sum, phase) => sum + (steps[phase.key] ?? 0), 0)}
                            className="h-2"
                        />
                        <dl className="grid gap-2">
                            {measured.map((phase) => (
                                <div key={phase.key} className="flex items-center gap-2.5">
                                    <span aria-hidden className={cn('size-2 shrink-0 rounded-full', phase.color)} />
                                    <dt className="flex-1 text-muted-foreground">{long[phase.key]}</dt>
                                    <dd className="font-mono tabular-nums">{formatDuration(steps[phase.key])}</dd>
                                </div>
                            ))}
                        </dl>
                    </>
                )}
                <dl className={cn('grid gap-2', hasSteps && 'border-t pt-4')}>
                    <Detail label={t('monitors.timing.median')}>
                        <span className="font-mono tabular-nums">{formatDuration(timings.p50_ms)}</span>
                    </Detail>
                    <Detail label={t('monitors.timing.p95')}>
                        <span className="font-mono tabular-nums">{formatDuration(timings.p95_ms)}</span>
                    </Detail>
                    <Detail label={t('monitors.timing.p99')}>
                        <span className="font-mono tabular-nums">{formatDuration(timings.p99_ms)}</span>
                    </Detail>
                </dl>
                {hasSteps && <p className="text-xs text-subtle">{t('monitors.timing.note')}</p>}
            </div>
        </section>
    );
}

function Incidents({ incidents }: { incidents: Incident[] }) {
    return (
        <section className="rounded-xl border bg-card">
            <div className="flex items-baseline justify-between gap-4 border-b px-5 py-3">
                <h2 className="text-sm font-semibold">{t('monitors.show.incidents.title')}</h2>
                <Link
                    href="/incidents"
                    className="rounded-sm text-xs text-muted-foreground underline-offset-4 outline-none hover:text-foreground hover:underline focus-visible:ring-[3px] focus-visible:ring-ring/50"
                >
                    {t('monitors.show.incidents.all')}
                </Link>
            </div>
            {incidents.length === 0 ? (
                <p className="flex items-center gap-2 px-5 py-4 text-sm text-muted-foreground">
                    <CircleCheck className="size-4 shrink-0 text-status-up" /> {t('monitors.show.incidents.none')}
                </p>
            ) : (
                <ul className="divide-y text-sm">
                    {incidents.map((incident) => (
                        <li
                            key={incident.id}
                            className="relative grid gap-1 px-5 py-3 transition-colors hover:bg-surface-raised/50"
                        >
                            <Link
                                href={`/incidents/${incident.id}`}
                                aria-label={t('monitors.show.incidents.open')}
                                className="absolute inset-0 outline-none focus-visible:ring-[3px] focus-visible:ring-ring/50 focus-visible:ring-inset"
                            />
                            <div className="flex items-center gap-2.5">
                                <StatusDot status={incident.resolved_at ? 'paused' : 'down'} still />
                                <span
                                    className="line-clamp-2 min-w-0 flex-1 font-medium wrap-anywhere"
                                    title={incident.cause ?? undefined}
                                >
                                    {incident.cause ?? t('monitors.show.incidents.unknown')}
                                </span>
                                {!incident.resolved_at && (
                                    <span className="shrink-0 rounded-full border border-status-down/40 px-1.5 text-[11px] text-status-down">
                                        {t('monitors.show.incidents.ongoing')}
                                    </span>
                                )}
                            </div>
                            <p className="pl-5 font-mono text-xs text-muted-foreground">
                                <Time value={incident.started_at} />
                                {incident.resolved_at && (
                                    <>
                                        {' · '}
                                        {t('monitors.show.incidents.lasted', {
                                            duration: formatSpan(incident.started_at, incident.resolved_at),
                                        })}
                                    </>
                                )}
                            </p>
                        </li>
                    ))}
                </ul>
            )}
        </section>
    );
}

interface Alerting {
    automations: { id: string; name: string }[];
    channels: { id: string; name: string; kind: ChannelKind }[];
    all_channels: boolean;
    /** Whether an automation alerts channels chosen in the automation itself. */
    names_channels: boolean;
}

/** Who hears of it when the monitor goes down: the automations that take it in and the channels they can reach. */
function AlertingCard({ alerting, isAdmin }: { alerting: Alerting; isAdmin: boolean }) {
    const isSilent = alerting.automations.length === 0;

    return (
        <section className="rounded-xl border bg-card">
            <div className="flex items-baseline justify-between gap-4 border-b px-5 py-3">
                <h2 className="text-sm font-semibold">{t('monitors.show.alerting.title')}</h2>
                {isAdmin && (
                    <Link
                        href="/automations"
                        className="rounded-sm text-xs text-muted-foreground underline-offset-4 outline-none hover:text-foreground hover:underline focus-visible:ring-[3px] focus-visible:ring-ring/50"
                    >
                        {t('monitors.show.alerting.manage')}
                    </Link>
                )}
            </div>
            {isSilent ? (
                <p className="flex items-start gap-2 px-5 py-4 text-sm text-status-degraded">
                    <TriangleAlert className="mt-0.5 size-4 shrink-0" />
                    {t('monitors.show.alerting.silent')}
                </p>
            ) : (
                <div className="grid gap-4 px-5 py-4 text-sm">
                    <div className="grid gap-1.5">
                        <h3 className="text-xs font-medium tracking-wide text-subtle uppercase">
                            {t('monitors.show.alerting.automations')}
                        </h3>
                        <ul className="grid gap-1">
                            {alerting.automations.map((automation) => (
                                <li key={automation.id} className="truncate">
                                    {isAdmin ? (
                                        <Link href={`/automations/${automation.id}/edit`} className="hover:underline">
                                            {automation.name}
                                        </Link>
                                    ) : (
                                        automation.name
                                    )}
                                </li>
                            ))}
                        </ul>
                    </div>
                    <div className="grid gap-1.5">
                        <h3 className="text-xs font-medium tracking-wide text-subtle uppercase">
                            {t(
                                alerting.all_channels
                                    ? 'monitors.show.alerting.allChannels'
                                    : 'monitors.show.alerting.ownChannels',
                            )}
                        </h3>
                        {alerting.channels.length === 0 ? (
                            <p className={alerting.names_channels ? 'text-muted-foreground' : 'text-status-degraded'}>
                                {t(
                                    alerting.names_channels
                                        ? 'monitors.show.alerting.namedChannels'
                                        : 'monitors.show.alerting.noChannels',
                                )}
                            </p>
                        ) : (
                            <ul className="grid gap-1">
                                {alerting.channels.map((channel) => {
                                    const Icon = channelIcons[channel.kind];

                                    return (
                                        <li key={channel.id} className="flex min-w-0 items-center gap-2">
                                            <Icon className="size-3.5 shrink-0 text-muted-foreground" />
                                            <span className="truncate">{channel.name}</span>
                                        </li>
                                    );
                                })}
                            </ul>
                        )}
                    </div>
                </div>
            )}
        </section>
    );
}

/** What was done to the monitor and what it went through, for admins. The log has the rest. */
function Activity({ monitor, entries }: { monitor: MonitorSummary; entries: LogEntry[] }) {
    return (
        <section className="rounded-xl border bg-card">
            <div className="flex items-baseline justify-between gap-4 border-b px-5 py-3">
                <h2 className="text-sm font-semibold">{t('monitors.show.activity.title')}</h2>
                <Link
                    href={`/logs?subject=${monitor.id}`}
                    className="rounded-sm text-xs text-muted-foreground underline-offset-4 outline-none hover:text-foreground hover:underline focus-visible:ring-[3px] focus-visible:ring-ring/50"
                >
                    {t('monitors.show.activity.all')}
                </Link>
            </div>
            {entries.length === 0 ? (
                <p className="px-5 py-4 text-sm text-muted-foreground">{t('monitors.show.activity.none')}</p>
            ) : (
                <ul className="divide-y text-sm">
                    {entries.map((entry) => (
                        <li key={entry.id} className="grid gap-1 px-5 py-3">
                            <div className="flex items-baseline gap-2.5">
                                <StatusDot
                                    status={
                                        entry.level === 'error'
                                            ? 'down'
                                            : entry.level === 'warning'
                                              ? 'degraded'
                                              : 'paused'
                                    }
                                    still
                                />
                                <span className="min-w-0 flex-1 wrap-anywhere">
                                    <LogSentence entry={entry} canOpen={false} />
                                </span>
                            </div>
                            <p className="truncate pl-5 font-mono text-xs text-muted-foreground">
                                <Time value={entry.created_at} />
                                {' · '}
                                <span className="font-sans">{logActor(entry)}</span>
                            </p>
                        </li>
                    ))}
                </ul>
            )}
        </section>
    );
}

function Details({ monitor, settings }: { monitor: MonitorSummary; settings: MonitorSettings }) {
    return (
        <section className="rounded-xl border bg-card">
            <h2 className="border-b px-5 py-3 text-sm font-semibold">{t('monitors.show.details.title')}</h2>
            <dl className="grid grid-cols-1 gap-2.5 px-5 py-4 text-sm">
                <Detail label={t('monitors.show.details.kind')}>{t(`monitors.kind.${monitor.kind}`)}</Detail>
                {monitor.target && (
                    <Detail label={t('monitors.show.details.target')}>
                        <span className="block truncate font-mono text-xs" title={monitor.target}>
                            {monitor.target}
                        </span>
                    </Detail>
                )}
                {settings.push ? (
                    <PushDetails monitor={monitor} settings={settings} push={settings.push} />
                ) : (
                    <>
                        <Detail label={t('monitors.show.details.interval')}>
                            {formatInterval(monitor.interval_seconds)}
                        </Detail>
                        <Detail label={t('monitors.show.details.timeout')}>
                            {formatInterval(settings.timeout_seconds)}
                        </Detail>
                        <Detail label={t('monitors.show.details.retries')}>{formatCount(settings.retries)}</Detail>
                    </>
                )}
                {monitor.degraded_after_ms !== null && (
                    <Detail label={t('monitors.show.details.degradedAfter')}>
                        {formatDuration(monitor.degraded_after_ms)}
                    </Detail>
                )}
                {monitor.certificate_expires_at && (
                    <Detail label={t('monitors.show.details.certificate')}>
                        <Certificate
                            expiresAt={monitor.certificate_expires_at}
                            warningDays={monitor.certificate_warning_days ?? CERTIFICATE_WARNING_DAYS}
                        />
                    </Detail>
                )}
                {settings.inverted && (
                    <Detail label={t('monitors.show.details.inverted')}>
                        {t('monitors.show.details.invertedValue')}
                    </Detail>
                )}
                {monitor.service && (
                    <Detail label={t('monitors.show.details.service')}>
                        <Link href={`/services/${monitor.service.id}`} className="hover:underline">
                            {monitor.service.name}
                        </Link>
                    </Detail>
                )}
                {monitor.group && (
                    <Detail label={t('monitors.show.details.group')}>
                        <Link href={`/groups/${monitor.group.id}`} className="hover:underline">
                            {monitor.group.name}
                        </Link>
                    </Detail>
                )}
                {monitor.environment && (
                    <Detail label={t('monitors.show.details.environment')}>{monitor.environment.name}</Detail>
                )}
                <Detail label={t('monitors.show.details.created')}>
                    <Time value={settings.created_at} format="relative" />
                </Detail>
            </dl>
        </section>
    );
}

/** When the job is expected, and what it takes to be alerted. */
function PushDetails({
    monitor,
    settings,
    push,
}: {
    monitor: MonitorSummary;
    settings: MonitorSettings;
    push: PushSettings;
}) {
    return (
        <>
            {push.schedule ? (
                <>
                    <Detail label={t('monitors.show.details.schedule')}>
                        <span className="font-mono text-xs">{push.schedule.expression}</span>
                    </Detail>
                    <Detail label={t('monitors.show.details.timezone')}>{push.schedule.timezone}</Detail>
                </>
            ) : (
                <Detail label={t('monitors.show.details.expectedEvery')}>
                    {formatInterval(monitor.interval_seconds)}
                </Detail>
            )}
            <Detail label={t('monitors.show.details.grace')}>{formatInterval(push.grace_seconds)}</Detail>
            <Detail label={t('monitors.show.details.maxRun')}>{formatInterval(push.max_run_seconds)}</Detail>
            <Detail label={t('monitors.show.details.alertAfter')}>
                {settings.retries === 0
                    ? t('monitors.show.details.failures.one')
                    : t('monitors.show.details.failures.other', { count: formatCount(settings.retries + 1) })}
            </Detail>
        </>
    );
}

/** Two weeks is when a renewal that should have happened by itself clearly has not. */
const CERTIFICATE_WARNING_DAYS = 14;

function Certificate({ expiresAt, warningDays }: { expiresAt: string; warningDays: number }) {
    const daysLeft = (new Date(expiresAt).getTime() - Date.now()) / 86_400_000;

    return (
        <Time
            value={expiresAt}
            format="relative"
            className={cn(daysLeft < 0 ? 'text-status-down' : daysLeft < warningDays && 'text-status-degraded')}
        >
            {(time) =>
                t(
                    daysLeft < 0
                        ? 'monitors.show.details.certificateExpired'
                        : 'monitors.show.details.certificateValue',
                    { time },
                )
            }
        </Time>
    );
}

function Detail({ label, children }: { label: string; children: ReactNode }) {
    return (
        <div className="flex items-baseline justify-between gap-4">
            <dt className="shrink-0 text-muted-foreground">{label}</dt>
            <dd className="min-w-0 text-right">{children}</dd>
        </div>
    );
}

/** What is wrong right now, above everything else, so nobody has to piece it together from the chart and the list. */
function Outage({ incident }: { incident: Incident }) {
    return (
        <section
            aria-label={t('monitors.show.outage.label')}
            className="mt-6 flex flex-col items-start gap-x-4 gap-y-3 rounded-xl border border-status-down/40 bg-status-down/10 px-5 py-4 text-sm sm:flex-row sm:items-center"
        >
            <div className="grid min-w-0 gap-0.5 sm:flex-1">
                <p className="font-medium text-status-down">
                    {t('monitors.show.outage.title', {
                        duration: formatSpan(incident.started_at, new Date().toISOString()),
                    })}
                </p>
                <p className="min-w-0 text-muted-foreground">
                    <span className="font-mono text-xs whitespace-nowrap">
                        {t('monitors.show.outage.since', { time: formatDateTime(incident.started_at) })}
                    </span>
                    {' · '}
                    <span className="break-words">{incident.cause ?? t('monitors.show.incidents.unknown')}</span>
                </p>
            </div>
            <Button variant="outline" size="sm" asChild>
                <Link href={`/incidents/${incident.id}`}>
                    {t('monitors.show.outage.view')} <ArrowRight />
                </Link>
            </Button>
        </section>
    );
}

/** What the page of a push monitor is waiting for: a job that runs now, or the next time it should. */
function Expected({ push }: { push: PushSettings }) {
    const at = push.run_started_at ?? push.expected_at;

    if (!at) {
        return null;
    }

    return (
        <p className="mt-6 flex items-center gap-2 text-sm text-muted-foreground">
            {push.run_started_at ? <Loader className="size-4 text-brand" /> : <Clock className="size-4" />}
            <Time value={at}>
                {(time) => t(push.run_started_at ? 'monitors.show.running' : 'monitors.show.expected', { time })}
            </Time>
        </p>
    );
}

function PlannedMaintenance({ windows }: { windows: MonitorMaintenance[] }) {
    return (
        <section
            aria-label={t('maintenance.monitor.title')}
            className="mt-6 grid gap-2 rounded-xl border border-status-maintenance/40 bg-status-maintenance/10 px-5 py-4"
        >
            {windows.map((window) => (
                <div key={window.id} className="flex flex-wrap items-center gap-x-3 gap-y-1 text-sm">
                    <Wrench className="size-4 shrink-0 text-status-maintenance" />
                    <span className="font-medium">{window.title}</span>
                    <span className="text-muted-foreground">
                        {window.active
                            ? t('maintenance.monitor.active', { time: formatMoment(window.ends_at) })
                            : t('maintenance.monitor.upcoming', { time: formatMoment(window.starts_at) })}
                    </span>
                    {window.recurrence && (
                        <span className="font-mono text-xs text-subtle">{formatSchedule(window.recurrence)}</span>
                    )}
                </div>
            ))}
        </section>
    );
}
