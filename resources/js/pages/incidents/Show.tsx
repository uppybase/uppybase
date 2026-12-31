import { Time } from '@/components/time';
import { Head, Link, router } from '@inertiajs/react';
import {
    Boxes,
    ChevronLeft,
    FolderClosed,
    MessageSquare,
    Pause,
    Play,
    RefreshCw,
    Trash2,
    TriangleAlert,
    Wrench,
} from 'lucide-react';
import type { ReactNode } from 'react';

import { channelIcons } from '@/components/channel-icon';
import { CheckList } from '@/components/check-list';
import { CloseIncident, IncidentUpdateForm } from '@/components/incident-report';
import { IncidentChart } from '@/components/incident-chart';
import { checkNow, togglePause } from '@/components/monitor-actions';
import { ServiceStatusDot } from '@/components/service-status';
import { StatusDot } from '@/components/status-dot';
import { Button } from '@/components/ui/button';
import { useIsAdmin } from '@/hooks/use-is-admin';
import { useLive } from '@/hooks/use-live';
import { AppLayout } from '@/layouts/app-layout';
import { formatCount, formatDateTime, formatRelative, formatSpan } from '@/lib/format';
import { t } from '@/lib/i18n';
import { cn } from '@/lib/utils';
import type { CheckResult, IncidentSummary, MonitorGroup, TimelineStep } from '@/types';

interface Props {
    incident: IncidentSummary;
    /** The service the monitor sits in, if any. */
    service: { id: string; name: string } | null;
    /** The group of the monitor or the service. */
    group: MonitorGroup | null;
    /** The service incident this one is part of. */
    parent: { id: string; service: string } | null;
    /** The other services a service incident dragged along, with the worst it did to them. */
    affected: { id: string; name: string; status: 'down' | 'degraded' }[];
    /** What happened, from the first failed check to the recovery, oldest first. */
    timeline: TimelineStep[];
    /** The monitor's checks from shortly before the incident to shortly after it, newest first. */
    results: CheckResult[];
    /** How many subscribers of status pages an email about the service would reach. */
    reach: number;
}

export default function Show({ incident, service, group, parent, affected, timeline, results, reach }: Props) {
    useLive(['incident', 'parent', 'affected', 'timeline', 'results']);
    const isAdmin = useIsAdmin();
    const { monitor } = incident;
    const cause = incident.cause ?? t('incidents.unknown');

    const isOpen = incident.resolved_at === null;
    const isDegraded = incident.reported_as === 'degraded';
    const started = new Date(incident.started_at).getTime();
    const ended = incident.resolved_at ? new Date(incident.resolved_at).getTime() : Infinity;
    // A failed check belongs to the outage wherever it falls: the check that opens an incident is stamped just
    // before it, and with retries a few more come first.
    const isDuring = (result: CheckResult) => {
        const time = new Date(result.checked_at).getTime();

        return !result.up || (time >= started && time <= ended);
    };
    const failed = results.filter((result) => !result.up).length;

    return (
        <>
            <Head title={`${monitor?.name ?? incident.service?.name ?? cause} · ${t('incidents.title')}`} />

            <Link
                href="/incidents"
                className="inline-flex items-center gap-1 text-sm text-muted-foreground transition-colors hover:text-foreground"
            >
                <ChevronLeft className="size-4" /> {t('incidents.back')}
            </Link>

            <div className="mt-2 flex flex-wrap items-start justify-between gap-4">
                <div className="min-w-0">
                    <h1 className="flex items-center gap-3 text-2xl font-semibold tracking-tight">
                        <StatusDot
                            status={isOpen ? (incident.reported_as ?? 'down') : 'paused'}
                            className="size-3"
                            still={!isOpen}
                        />
                        {/* A person's own words are worth reading in full. */}
                        <span className={cn(incident.reported_as ? 'break-words' : 'truncate')}>{cause}</span>
                    </h1>
                    <p className="mt-1 flex min-w-0 items-center gap-1.5 text-sm text-muted-foreground">
                        {monitor && (
                            <Link
                                href={`/monitors/${monitor.id}`}
                                className="truncate font-medium text-foreground hover:underline"
                            >
                                {monitor.name}
                            </Link>
                        )}
                        {incident.service && (
                            <Link
                                href={`/services/${incident.service.id}`}
                                className="inline-flex min-w-0 items-center gap-1 font-medium text-foreground hover:underline"
                            >
                                <Boxes className="size-3.5 shrink-0" />
                                <span className="truncate">{incident.service.name}</span>
                            </Link>
                        )}
                        {service && (
                            <>
                                <span aria-hidden className="text-subtle">
                                    ·
                                </span>
                                <Link
                                    href={`/services/${service.id}`}
                                    className="inline-flex shrink-0 items-center gap-1 hover:text-foreground hover:underline"
                                >
                                    <Boxes className="size-3.5" /> {service.name}
                                </Link>
                            </>
                        )}
                        {group && (
                            <>
                                <span aria-hidden className="text-subtle">
                                    ·
                                </span>
                                <Link
                                    href={`/groups/${group.id}`}
                                    aria-label={t('monitors.group.openNamed', { name: group.name })}
                                    className="inline-flex max-w-[45%] shrink-0 items-center gap-1 hover:text-foreground hover:underline"
                                >
                                    <FolderClosed className="size-3.5 shrink-0" />
                                    <span className="truncate">{group.name}</span>
                                </Link>
                            </>
                        )}
                        {monitor?.target && (
                            <>
                                <span aria-hidden className="text-subtle">
                                    ·
                                </span>
                                <span className="truncate font-mono">{monitor.target}</span>
                            </>
                        )}
                    </p>
                </div>
                <div className="flex flex-wrap items-center gap-2">
                    {isAdmin && isOpen && monitor && (
                        <>
                            {monitor.kind !== 'push' && (
                                <Button
                                    variant="outline"
                                    size="sm"
                                    disabled={monitor.paused}
                                    onClick={() => checkNow(monitor)}
                                >
                                    <RefreshCw /> {t('monitors.row.checkNow')}
                                </Button>
                            )}
                            <Button variant="outline" size="sm" onClick={() => togglePause(monitor)}>
                                {monitor.paused ? <Play /> : <Pause />}
                                {t(monitor.paused ? 'monitors.row.resume' : 'monitors.row.pause')}
                            </Button>
                            <Button variant="outline" size="sm" asChild>
                                <Link href={`/maintenance/create?monitors=${monitor.id}`}>
                                    <Wrench /> {t('services.planMaintenance')}
                                </Link>
                            </Button>
                        </>
                    )}
                    {isAdmin && incident.can_close && <CloseIncident incidentId={incident.id} />}
                    {incident.service && (
                        <Button variant="outline" size="sm" asChild>
                            <Link href={`/services/${incident.service.id}`}>{t('incidents.show.service')}</Link>
                        </Button>
                    )}
                    {monitor && (
                        <Button variant="outline" size="sm" asChild>
                            <Link href={`/monitors/${monitor.id}`}>{t('incidents.show.monitor')}</Link>
                        </Button>
                    )}
                </div>
            </div>

            {parent && (
                <p className="mt-4 rounded-xl border bg-card px-5 py-3 text-sm text-muted-foreground">
                    {t('incidents.show.partOf')}{' '}
                    <Link href={`/incidents/${parent.id}`} className="font-medium text-foreground hover:underline">
                        {parent.service}
                    </Link>
                </p>
            )}

            <dl className="mt-6 grid grid-cols-2 gap-3 lg:grid-cols-4">
                <Fact
                    label={t('incidents.show.status')}
                    value={isOpen ? t('incidents.ongoing') : t('incidents.show.resolved')}
                    detail={incident.reported_as ? t(`incidents.reportedAs.${incident.reported_as}`) : undefined}
                    className={cn(isOpen && (isDegraded ? 'text-status-degraded' : 'text-status-down'))}
                />
                <Fact
                    label={t('incidents.show.started')}
                    value={formatDateTime(incident.started_at)}
                    detail={formatRelative(incident.started_at)}
                />
                <Fact
                    label={t('incidents.show.ended')}
                    value={
                        incident.resolved_at
                            ? formatDateTime(incident.resolved_at)
                            : t(isDegraded ? 'incidents.show.stillDegraded' : 'incidents.show.stillDown')
                    }
                />
                <Fact
                    label={t('incidents.show.duration')}
                    value={formatSpan(incident.started_at, incident.resolved_at ?? new Date().toISOString())}
                    detail={monitor ? `${formatCount(failed)} ${t('incidents.show.failed').toLowerCase()}` : undefined}
                />
            </dl>

            {results.some((result) => result.up && result.response_time_ms !== null) && (
                <section className="mt-3 rounded-xl border bg-card">
                    <div className="flex flex-wrap items-baseline justify-between gap-x-4 gap-y-1 border-b px-5 py-3">
                        <h2 className="text-sm font-semibold">{t('incidents.show.chart.title')}</h2>
                        <span className="text-xs text-subtle">{t('incidents.show.chart.hint')}</span>
                    </div>
                    <div className="px-5 py-4">
                        <IncidentChart
                            results={results}
                            startedAt={incident.started_at}
                            resolvedAt={incident.resolved_at}
                            label={t('incidents.show.chart.title')}
                        />
                    </div>
                </section>
            )}

            {affected.length > 0 && (
                <section aria-labelledby="affected" className="mt-3 rounded-xl border bg-card">
                    <h2 id="affected" className="border-b px-5 py-3 text-sm font-semibold">
                        {t('incidents.show.affected')}
                    </h2>
                    <ul className="divide-y">
                        {affected.map((other) => (
                            <li key={other.id} className="flex items-center gap-3 px-5 py-3 text-sm">
                                <ServiceStatusDot status={other.status} />
                                <Link
                                    href={`/services/${other.id}`}
                                    className="min-w-0 truncate font-medium hover:underline"
                                >
                                    {other.name}
                                </Link>
                                <span className="ml-auto shrink-0 text-xs text-muted-foreground">
                                    {t(`incidents.show.affectedAs.${other.status}`)}
                                </span>
                            </li>
                        ))}
                    </ul>
                </section>
            )}

            <Timeline incident={incident} steps={timeline} canWrite={isAdmin} />

            {isAdmin && isOpen && incident.service && <IncidentUpdateForm incidentId={incident.id} reach={reach} />}

            {monitor && (
                <section className="mt-3 rounded-xl border bg-card">
                    <div className="flex flex-wrap items-baseline justify-between gap-x-4 gap-y-1 border-b px-5 py-3">
                        <h2 className="text-sm font-semibold">{t('incidents.show.checks')}</h2>
                        <span className="text-xs text-subtle">{t('incidents.show.checksHint')}</span>
                    </div>
                    {results.length === 0 ? (
                        <p className="px-5 py-10 text-center text-sm text-muted-foreground">
                            {t('incidents.show.noChecks')}
                        </p>
                    ) : (
                        // The checks outside the incident give its before and after, so they sit back a little.
                        <CheckList
                            isPush={monitor?.kind === 'push'}
                            results={results}
                            rowClassName={(result) => cn(!isDuring(result) && 'opacity-60')}
                        />
                    )}
                </section>
            )}
        </>
    );
}

Show.layout = (page: ReactNode) => <AppLayout>{page}</AppLayout>;

function Timeline({
    incident,
    steps,
    canWrite,
}: {
    incident: IncidentSummary;
    steps: TimelineStep[];
    canWrite: boolean;
}) {
    const isOpen = incident.resolved_at === null;
    const isDegraded = incident.reported_as === 'degraded';
    const hasAlerts = steps.some((step) => step.kind === 'alert');

    return (
        <section aria-labelledby="timeline" className="mt-3 rounded-xl border bg-card">
            <h2 id="timeline" className="border-b px-5 py-3 text-sm font-semibold">
                {t('incidents.show.timeline.title')}
            </h2>
            <ol className="px-5 py-4">
                {steps.map((step, index) => (
                    <Step
                        // Of the other steps none ever leaves, so their place in the list identifies them.
                        key={step.kind === 'update' ? step.id : index}
                        step={step}
                        incident={incident}
                        isLast={!isOpen && index === steps.length - 1}
                        canWrite={canWrite}
                    />
                ))}
                {isOpen && (
                    <Row
                        marker={
                            <span
                                className={cn(
                                    'size-2.5 rounded-full border-2',
                                    isDegraded ? 'border-status-degraded' : 'border-status-down',
                                )}
                            />
                        }
                        title={t(`incidents.show.timeline.${isDegraded ? 'ongoingDegraded' : 'ongoing'}`)}
                        detail={t(`incidents.show.timeline.${isDegraded ? 'ongoingDegradedFor' : 'ongoingFor'}`, {
                            duration: formatSpan(incident.started_at, new Date().toISOString()),
                        })}
                        isLast
                    />
                )}
            </ol>
            {!hasAlerts && (
                <p className="border-t px-5 py-3 text-xs text-subtle">
                    {t(`incidents.show.timeline.${incident.service ? 'alertsPerMonitor' : 'noAlerts'}`)}
                </p>
            )}
        </section>
    );
}

const alertKeys = {
    alert: 'alert',
    reminder: 'reminder',
    recovery: 'recovery',
    escalation: 'escalation',
    last_reminder: 'lastReminder',
} as const;

function Step({
    step,
    incident,
    isLast,
    canWrite,
}: {
    step: TimelineStep;
    incident: IncidentSummary;
    isLast: boolean;
    canWrite: boolean;
}) {
    switch (step.kind) {
        case 'failed_check':
            return (
                <Row
                    marker={<span className="size-2.5 rounded-full border-2 border-status-down" />}
                    title={t(`incidents.show.timeline.${step.first ? 'firstFailure' : 'retryFailed'}`)}
                    detail={step.message}
                    at={step.at}
                    isLast={isLast}
                />
            );
        case 'down':
            return (
                <Row
                    marker={<span className="size-2.5 rounded-full bg-status-down" />}
                    title={t('incidents.show.timeline.down')}
                    detail={step.cause}
                    at={step.at}
                    isLast={isLast}
                    className="font-semibold text-status-down"
                />
            );
        case 'reported':
            return (
                <Row
                    marker={
                        <span
                            className={cn(
                                'size-2.5 rounded-full',
                                step.status === 'degraded' ? 'bg-status-degraded' : 'bg-status-down',
                            )}
                        />
                    }
                    title={t(`incidents.show.timeline.reported.${step.status}`, {
                        name: step.by ?? t('incidents.show.timeline.someone'),
                    })}
                    at={step.at}
                    isLast={isLast}
                    className={cn(
                        'font-semibold',
                        step.status === 'degraded' ? 'text-status-degraded' : 'text-status-down',
                    )}
                />
            );
        case 'update':
            return (
                <Row
                    marker={<MessageSquare className="size-4 text-muted-foreground" aria-hidden="true" />}
                    title={
                        <span className="flex flex-wrap items-center gap-2">
                            {step.author ?? t('incidents.show.timeline.someone')}
                            <span className="rounded-full border px-1.5 text-[11px] leading-5 font-normal text-muted-foreground">
                                {t(`incidents.updates.${step.public ? 'isPublic' : 'isInternal'}`)}
                            </span>
                            {canWrite && (
                                <button
                                    type="button"
                                    aria-label={t('incidents.updates.delete')}
                                    title={t('incidents.updates.delete')}
                                    onClick={() =>
                                        router.delete(`/incidents/${incident.id}/updates/${step.id}`, {
                                            preserveScroll: true,
                                        })
                                    }
                                    className="rounded-sm text-subtle outline-none hover:text-destructive focus-visible:ring-[3px] focus-visible:ring-ring/50"
                                >
                                    <Trash2 className="size-3.5" />
                                </button>
                            )}
                        </span>
                    }
                    detail={<span className="whitespace-pre-line">{step.body}</span>}
                    at={step.at}
                    isLast={isLast}
                />
            );
        case 'alert': {
            const isOut = step.status === 'sent' || step.status === 'queued';
            const Icon = isOut ? channelIcons[step.channel_kind] : TriangleAlert;
            const details = {
                queued: null,
                sent: null,
                failed: step.error ?? t('incidents.show.timeline.failedHint'),
                held: t('incidents.show.timeline.heldHint'),
            };

            return (
                <Row
                    marker={
                        <Icon
                            className={cn(
                                'size-4',
                                step.status === 'failed' ? 'text-status-degraded' : 'text-muted-foreground',
                            )}
                            aria-hidden="true"
                        />
                    }
                    title={t(`incidents.show.timeline.${step.status}.${alertKeys[step.alert]}`, {
                        channel: step.channel_name,
                    })}
                    detail={details[step.status]}
                    at={step.at}
                    isLast={isLast}
                />
            );
        }
        case 'monitor':
            return (
                <Row
                    marker={
                        <span
                            className={cn(
                                'size-2.5 rounded-full border-2',
                                step.recovered ? 'border-status-up' : 'border-status-down',
                            )}
                        />
                    }
                    title={
                        <Link href={`/incidents/${step.incident_id}`} className="hover:underline">
                            {t(`incidents.show.timeline.${step.recovered ? 'monitorUp' : 'monitorDown'}`, {
                                name: step.name,
                            })}
                        </Link>
                    }
                    detail={step.cause}
                    at={step.at}
                    isLast={isLast}
                />
            );
        case 'affected':
            return (
                <Row
                    marker={<Boxes className="size-4 text-muted-foreground" aria-hidden="true" />}
                    title={t(`incidents.show.timeline.${step.ended ? 'released' : 'affected'}.${step.status}`, {
                        name: step.service.name,
                    })}
                    at={step.at}
                    isLast={isLast}
                />
            );
        case 'recovered':
            return (
                <Row
                    marker={<span className="size-2.5 rounded-full bg-status-up" />}
                    title={t('incidents.show.timeline.recovered')}
                    detail={t(
                        `incidents.show.timeline.${incident.reported_as === 'degraded' ? 'degradedFor' : 'recoveredAfter'}`,
                        {
                            duration: formatSpan(incident.started_at, step.at),
                        },
                    )}
                    at={step.at}
                    isLast={isLast}
                    className="font-semibold text-status-up"
                />
            );
    }
}

function Row({
    marker,
    title,
    detail,
    at,
    isLast,
    className,
}: {
    marker: ReactNode;
    title: ReactNode;
    detail?: ReactNode;
    at?: string;
    isLast: boolean;
    className?: string;
}) {
    return (
        <li className="relative flex gap-3 pb-4 last:pb-0">
            {!isLast && (
                <span aria-hidden="true" className="absolute top-5 bottom-0 left-2 w-px -translate-x-1/2 bg-border" />
            )}
            <span className="flex h-5 w-4 shrink-0 items-center justify-center">{marker}</span>
            <div className="flex min-w-0 flex-1 flex-wrap items-baseline justify-between gap-x-4 gap-y-0.5">
                <div className="grid min-w-0 gap-0.5">
                    <span className={cn('text-sm font-medium', className)}>{title}</span>
                    {detail && <span className="text-sm break-words text-muted-foreground">{detail}</span>}
                </div>
                {at && <Time value={at} className="shrink-0 font-mono text-xs text-muted-foreground tabular-nums" />}
            </div>
        </li>
    );
}

function Fact({
    label,
    value,
    detail,
    className,
}: {
    label: string;
    value: string;
    detail?: string;
    className?: string;
}) {
    return (
        <div className="rounded-xl border bg-card px-5 py-4">
            <dt className="text-xs font-medium tracking-wide text-subtle uppercase">{label}</dt>
            <dd className="mt-1 grid gap-0.5">
                <span className={cn('truncate font-mono text-base font-medium tabular-nums', className)}>{value}</span>
                {detail && <span className="truncate text-xs text-muted-foreground">{detail}</span>}
            </dd>
        </div>
    );
}
