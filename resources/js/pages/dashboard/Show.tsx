import { Time } from '@/components/time';
import { EmptyState } from '@/components/empty-state';
import { Head, Link } from '@inertiajs/react';
import { ArrowRight, CircleCheck, MailWarning, Plus, Wrench } from 'lucide-react';
import type { ReactNode } from 'react';

import { EngineWarning, type Engine } from '@/components/engine-warning';
import { GettingStarted, type Onboarding } from '@/components/getting-started';
import { OutageSummary, type Outage } from '@/components/outage-summary';
import { ServiceStatusLabel } from '@/components/service-status';
import { StatusDot, statusLabel, type DisplayStatus } from '@/components/status-dot';
import { Button } from '@/components/ui/button';
import { useIsAdmin } from '@/hooks/use-is-admin';
import { useKept } from '@/hooks/use-kept';
import { useLive } from '@/hooks/use-live';
import { AppLayout } from '@/layouts/app-layout';
import { formatDateTime, formatDuration, formatSpan, formatUptime } from '@/lib/format';
import { t } from '@/lib/i18n';
import { cn } from '@/lib/utils';
import type { ServiceStatus } from '@/types/services';

/** A monitor that is down or slow, with the incident open on it, if any. */
interface Attention {
    id: string;
    name: string;
    target: string | null;
    status: Extract<DisplayStatus, 'down' | 'degraded'>;
    since: string | null;
    incident: { id: string; cause: string | null; started_at: string } | null;
}

/** A monitor going down or coming back. */
interface Event {
    incident_id: string;
    monitor_id: string;
    monitor: string;
    recovered: boolean;
    at: string;
    cause: string | null;
}
interface MaintenanceAhead {
    id: string;
    title: string;
    starts_at: string;
    ends_at: string;
    active: boolean;
    all_monitors: boolean;
    monitors: number;
}

interface Props {
    engine: Engine;
    /** The getting-started list, for an admin who has neither finished nor dismissed it. */
    onboarding: Onboarding | null;
    total: number;
    counts: Partial<Record<DisplayStatus, number>>;
    /** The outage as a whole, once more is down than `attention` holds. */
    outage: Outage | null;
    /** The most alarming monitors; the counts tell how many there are in all. */
    attention: Attention[];
    uptime: { day: number | null; month: number | null };
    /** Follows right after the page itself. */
    avgResponseMs?: number | null;
    events: Event[];
    maintenance: MaintenanceAhead[];
    /** Email channels whose alerts have nowhere else to go when mail fails. Admins only. */
    channelsWithoutBackup: { id: string; name: string }[];
    /** The most alarming services that are not simply up. */
    services: { id: string; name: string; status: ServiceStatus; cause: { id: string; name: string } | null }[];
    /** How many of those there are, listed or not. */
    servicesTotal: number;
}

const countOrder: DisplayStatus[] = ['up', 'degraded', 'down', 'maintenance', 'pending', 'paused'];

export default function Show({
    engine,
    onboarding,
    total,
    counts,
    outage,
    attention,
    uptime,
    avgResponseMs,
    events,
    maintenance,
    channelsWithoutBackup,
    services,
    servicesTotal,
}: Props) {
    useLive([
        'engine',
        'onboarding',
        'total',
        'counts',
        'outage',
        'attention',
        'events',
        'maintenance',
        'channelsWithoutBackup',
        'services',
        'servicesTotal',
    ]);
    // Figures over a day and a month barely move, so they are asked for less often.
    useLive(['uptime', 'avgResponseMs'], 60_000);
    const response = useKept(avgResponseMs) ?? null;
    const isAdmin = useIsAdmin();

    return (
        <>
            <Head title={t('dashboard.title')} />

            <div className="flex flex-wrap items-center justify-between gap-4">
                <h1 className="text-2xl font-semibold tracking-tight">{t('dashboard.title')}</h1>
                {isAdmin && (
                    <Button asChild size="sm">
                        <Link href="/monitors/create">
                            <Plus /> {t('monitors.new')}
                        </Link>
                    </Button>
                )}
            </div>

            {!(engine.scheduler && engine.worker) && <EngineWarning engine={engine} />}

            {channelsWithoutBackup.length > 0 && <BackupHint channels={channelsWithoutBackup} />}

            {onboarding && <GettingStarted onboarding={onboarding} />}

            {total > 0 && (
                <>
                    <dl className="mt-6 grid grid-cols-2 gap-px overflow-hidden rounded-xl border bg-border lg:grid-cols-4">
                        <Stat label={t('dashboard.stats.monitors')} value={String(total)} href="/monitors">
                            <ul className="flex flex-wrap gap-x-3 gap-y-1 text-xs text-muted-foreground">
                                {countOrder.map(
                                    (status) =>
                                        (counts[status] ?? 0) > 0 && (
                                            <li key={status}>
                                                <Link
                                                    href={`/monitors?status=${status}`}
                                                    className="flex items-center gap-1.5 rounded-sm outline-none hover:text-foreground hover:underline focus-visible:ring-[3px] focus-visible:ring-ring/50"
                                                >
                                                    <StatusDot status={status} still />
                                                    <span className="font-mono text-foreground tabular-nums">
                                                        {counts[status]}
                                                    </span>
                                                    {statusLabel(status)}
                                                </Link>
                                            </li>
                                        ),
                                )}
                            </ul>
                        </Stat>
                        <Stat
                            label={t('dashboard.stats.uptimeDay')}
                            value={formatUptime(uptime.day)}
                            href="/incidents?period=7d"
                        />
                        <Stat
                            label={t('dashboard.stats.uptimeMonth')}
                            value={formatUptime(uptime.month)}
                            href="/incidents?period=30d"
                        />
                        <Stat label={t('dashboard.stats.response')} value={formatDuration(response)} />
                    </dl>

                    {outage && <OutageSummary outage={outage} />}

                    <NeedsAttention attention={attention} counts={counts} />

                    {services.length > 0 && (
                        <section aria-labelledby="services" className="mt-6 rounded-xl border bg-card">
                            <div className="flex items-center justify-between gap-4 border-b px-5 py-3">
                                <h2 id="services" className="text-sm font-semibold">
                                    {t('dashboard.services.title')}
                                </h2>
                                <Link href="/services" className="text-xs font-medium text-brand hover:underline">
                                    {t('dashboard.services.all')}
                                </Link>
                            </div>
                            <ul className="divide-y">
                                {services.map((service) => (
                                    <li key={service.id} className="flex items-center gap-4 px-5 py-3">
                                        <Link
                                            href={`/services/${service.id}`}
                                            className="min-w-0 flex-1 truncate font-medium hover:underline"
                                        >
                                            {service.name}
                                        </Link>
                                        {service.cause && (
                                            <span className="text-xs text-muted-foreground">
                                                {t('services.dependencies.because')} {service.cause.name}
                                            </span>
                                        )}
                                        <ServiceStatusLabel status={service.status} className="text-xs" />
                                    </li>
                                ))}
                            </ul>
                            {servicesTotal > services.length && (
                                <Link
                                    href="/services?problems=1"
                                    className="block border-t px-5 py-3 text-sm font-medium text-brand hover:underline"
                                >
                                    {t('dashboard.services.more', { count: servicesTotal })}
                                </Link>
                            )}
                        </section>
                    )}

                    <div className="mt-6 grid gap-6 lg:grid-cols-[minmax(0,3fr)_minmax(0,2fr)]">
                        <RecentEvents events={events} />
                        <UpcomingMaintenance windows={maintenance} isAdmin={isAdmin} />
                    </div>
                </>
            )}

            {total === 0 && !onboarding && (
                <EmptyState
                    className="mt-6"
                    title={t('monitors.empty.title')}
                    description={t('monitors.empty.description')}
                />
            )}
        </>
    );
}

Show.layout = (page: ReactNode) => <AppLayout>{page}</AppLayout>;

/** Says which email channels leave an alert with nowhere to go when mail itself does not work. */
function BackupHint({ channels }: { channels: Props['channelsWithoutBackup'] }) {
    return (
        <div
            role="status"
            className="mt-6 flex flex-wrap items-center gap-x-4 gap-y-2 rounded-xl border bg-card px-5 py-3 text-sm"
        >
            <MailWarning className="size-4 shrink-0 text-status-degraded" />
            <p className="min-w-0 flex-1 text-muted-foreground">
                {t(channels.length === 1 ? 'dashboard.backupHint.one' : 'dashboard.backupHint.other', {
                    name: channels[0].name,
                    count: channels.length,
                })}
            </p>
            <Link
                href={channels.length === 1 ? `/notifications/${channels[0].id}/edit` : '/notifications'}
                className="text-xs font-medium text-brand hover:underline"
            >
                {t('dashboard.backupHint.action')}
            </Link>
        </div>
    );
}

function Stat({
    label,
    value,
    href,
    children,
}: {
    label: string;
    value: string;
    /** Where the figure comes from, for a closer look. */
    href?: string;
    children?: ReactNode;
}) {
    const figure = <span className="font-mono text-2xl font-semibold tabular-nums">{value}</span>;

    return (
        <div className="grid content-start gap-1 bg-card px-5 py-4">
            <dt className="text-xs font-medium tracking-wide text-subtle uppercase">{label}</dt>
            <dd className="grid gap-2">
                {href ? (
                    <Link
                        href={href}
                        aria-label={`${label}: ${value}`}
                        className="justify-self-start rounded-sm outline-none hover:underline focus-visible:ring-[3px] focus-visible:ring-ring/50"
                    >
                        {figure}
                    </Link>
                ) : (
                    figure
                )}
                {children}
            </dd>
        </div>
    );
}

function Panel({ title, action, children }: { title: string; action?: ReactNode; children: ReactNode }) {
    return (
        <section className="rounded-xl border bg-card">
            <div className="flex items-center justify-between gap-4 border-b px-5 py-3">
                <h2 className="text-sm font-semibold">{title}</h2>
                {action}
            </div>
            {children}
        </section>
    );
}

function NeedsAttention({ attention, counts }: Pick<Props, 'attention' | 'counts'>) {
    const { down = 0, degraded = 0 } = counts;

    if (attention.length === 0) {
        return (
            <div className="mt-6 flex items-center gap-3 rounded-xl border border-status-up/30 bg-status-up/10 px-5 py-4 text-sm">
                <CircleCheck className="size-5 shrink-0 text-status-up" aria-hidden="true" />
                <p className="font-medium">{t('dashboard.attention.none')}</p>
            </div>
        );
    }

    const now = new Date().toISOString();

    return (
        <section aria-labelledby="attention" className="mt-6 rounded-xl border border-status-down/30 bg-card">
            <h2 id="attention" className="border-b px-5 py-3 text-sm font-semibold">
                {t('dashboard.attention.title')}
            </h2>
            <ul className="divide-y">
                {attention.map((monitor) => (
                    <li key={monitor.id} className="flex flex-wrap items-center gap-x-4 gap-y-2 px-5 py-3">
                        <StatusDot status={monitor.status} />
                        <div className="grid min-w-0 flex-1 gap-0.5">
                            <Link href={`/monitors/${monitor.id}`} className="truncate font-medium hover:underline">
                                {monitor.name}
                            </Link>
                            <p className="min-w-0 text-sm text-muted-foreground">
                                <span
                                    className={cn(
                                        'font-medium',
                                        monitor.status === 'down' ? 'text-status-down' : 'text-status-degraded',
                                    )}
                                >
                                    {monitor.status === 'down'
                                        ? t('dashboard.attention.down', {
                                              duration: formatSpan(
                                                  monitor.incident?.started_at ?? monitor.since ?? now,
                                                  now,
                                              ),
                                          })
                                        : t('dashboard.attention.degraded')}
                                </span>
                                {monitor.incident?.cause && (
                                    <>
                                        {' · '}
                                        <span className="break-words">{monitor.incident.cause}</span>
                                    </>
                                )}
                            </p>
                        </div>
                        {monitor.incident && (
                            <Button variant="outline" size="sm" asChild>
                                <Link href={`/incidents/${monitor.incident.id}`}>
                                    <span className="max-sm:sr-only">{t('monitors.show.outage.view')}</span>{' '}
                                    <ArrowRight />
                                </Link>
                            </Button>
                        )}
                    </li>
                ))}
            </ul>
            {down + degraded > attention.length && (
                <p className="flex flex-wrap gap-x-4 gap-y-1 border-t px-5 py-3 text-sm text-muted-foreground">
                    {t('dashboard.attention.all')}
                    {down > 0 && (
                        <Link href="/monitors?status=down" className="font-medium text-brand hover:underline">
                            {t('dashboard.attention.allDown', { count: down })}
                        </Link>
                    )}
                    {degraded > 0 && (
                        <Link href="/monitors?status=degraded" className="font-medium text-brand hover:underline">
                            {t('dashboard.attention.allDegraded', { count: degraded })}
                        </Link>
                    )}
                </p>
            )}
        </section>
    );
}

function RecentEvents({ events }: { events: Event[] }) {
    return (
        <Panel
            title={t('dashboard.events.title')}
            action={
                <Link href="/incidents" className="text-xs font-medium text-brand hover:underline">
                    {t('dashboard.events.all')}
                </Link>
            }
        >
            {events.length === 0 ? (
                <p className="px-5 py-6 text-sm text-muted-foreground">{t('dashboard.events.none')}</p>
            ) : (
                <ol className="divide-y">
                    {events.map((event) => (
                        <li key={`${event.incident_id}-${event.recovered}`}>
                            <Link
                                href={`/incidents/${event.incident_id}`}
                                className="flex items-center gap-3 px-5 py-3 text-sm transition-colors hover:bg-muted/50"
                            >
                                <StatusDot status={event.recovered ? 'up' : 'down'} still />
                                <span className="grid min-w-0 flex-1 gap-0.5">
                                    <span className="truncate">
                                        <span className="font-medium">{event.monitor}</span>{' '}
                                        <span className="text-muted-foreground">
                                            {event.recovered
                                                ? t('dashboard.events.recovered')
                                                : t('dashboard.events.down')}
                                        </span>
                                    </span>
                                    {!event.recovered && event.cause && (
                                        <span className="truncate text-xs text-muted-foreground">{event.cause}</span>
                                    )}
                                </span>
                                <Time
                                    value={event.at}
                                    format="relative"
                                    className="shrink-0 font-mono text-xs text-muted-foreground"
                                />
                            </Link>
                        </li>
                    ))}
                </ol>
            )}
        </Panel>
    );
}

function UpcomingMaintenance({ windows, isAdmin }: { windows: MaintenanceAhead[]; isAdmin: boolean }) {
    return (
        <Panel
            title={t('dashboard.maintenance.title')}
            action={
                <Link href="/maintenance" className="text-xs font-medium text-brand hover:underline">
                    {t('dashboard.maintenance.all')}
                </Link>
            }
        >
            {windows.length === 0 ? (
                <div className="grid gap-3 px-5 py-6 text-sm text-muted-foreground">
                    <p>{t('dashboard.maintenance.none')}</p>
                    {isAdmin && (
                        <Link href="/maintenance/create" className="font-medium text-brand hover:underline">
                            {t('dashboard.maintenance.schedule')}
                        </Link>
                    )}
                </div>
            ) : (
                <ul className="divide-y">
                    {windows.map((window) => (
                        <li key={window.id} className="flex items-start gap-3 px-5 py-3 text-sm">
                            <Wrench
                                className={cn(
                                    'mt-0.5 size-4 shrink-0',
                                    window.active ? 'text-status-maintenance' : 'text-subtle',
                                )}
                                aria-hidden="true"
                            />
                            <span className="grid min-w-0 flex-1 gap-0.5">
                                <span className="truncate font-medium">{window.title}</span>
                                <span className="text-xs text-muted-foreground">
                                    {window.active
                                        ? t('dashboard.maintenance.active', { until: formatDateTime(window.ends_at) })
                                        : t('dashboard.maintenance.starts', {
                                              time: formatDateTime(window.starts_at),
                                          })}
                                    {' · '}
                                    {window.all_monitors
                                        ? t('dashboard.maintenance.allMonitors')
                                        : window.monitors === 1
                                          ? t('dashboard.maintenance.monitors.one')
                                          : t('dashboard.maintenance.monitors.other', { count: window.monitors })}
                                </span>
                            </span>
                        </li>
                    ))}
                </ul>
            )}
        </Panel>
    );
}
