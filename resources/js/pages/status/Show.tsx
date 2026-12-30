import { Head, usePage } from '@inertiajs/react';
import { useTimePreferences } from '@/hooks/use-time-preferences';
import { CircleAlert, CircleCheck, CircleHelp, TriangleAlert, Wrench, type LucideIcon } from 'lucide-react';

import { announcementLevels } from '@/components/announcements';
import { GetUpdates } from '@/components/get-updates';
import { Logo } from '@/components/logo';
import { ServiceDaysBar } from '@/components/service-days-bar';
import { ServiceStatusDot } from '@/components/service-status';
import { StatusDot, displayStatus, type DisplayStatus } from '@/components/status-dot';
import { ThemeToggle } from '@/components/theme-toggle';
import { UptimeBar } from '@/components/uptime-bar';
import { WindowedList } from '@/components/windowed-list';
import { useLive } from '@/hooks/use-live';
import { useForcedTheme } from '@/hooks/use-theme';
import { toBuckets } from '@/lib/buckets';
import { formatDateMinute, formatRelative, formatSpan, formatUptime } from '@/lib/format';
import { useIsPhone } from '@/hooks/use-is-phone';
import { t } from '@/lib/i18n';
import { formatSchedule, formatWindow } from '@/lib/maintenance';
import { cn } from '@/lib/utils';
import type { OverallStatus, PageTheme, PublicService, PublicServiceStatus, PublicStatus } from '@/types';
import type { PublicMaintenance } from '@/types/maintenance';

interface Props {
    page: {
        name: string;
        description: string | null;
        logo_url: string | null;
        theme: PageTheme;
        footer_text: string | null;
        /** Whether visitors can leave an email address. */
        can_subscribe: boolean;
    };
    status: PublicStatus;
}

const banners: Record<OverallStatus, { icon: LucideIcon; className: string }> = {
    operational: { icon: CircleCheck, className: 'border-status-up/40 bg-status-up/10 text-status-up' },
    partial_outage: {
        icon: TriangleAlert,
        className: 'border-status-degraded/40 bg-status-degraded/10 text-status-degraded',
    },
    major_outage: { icon: CircleAlert, className: 'border-status-down/40 bg-status-down/10 text-status-down' },
    maintenance: {
        icon: Wrench,
        className: 'border-status-maintenance/40 bg-status-maintenance/10 text-status-maintenance',
    },
    unknown: { icon: CircleHelp, className: 'bg-card text-muted-foreground' },
};

/** Visitors never see a monitor as degraded: answering slowly is something the team watches, and to them it is up. */
type PublicState = Exclude<DisplayStatus, 'degraded'>;

const tones: Record<PublicState, string> = {
    up: 'text-status-up',
    down: 'text-status-down',
    pending: 'text-muted-foreground',
    paused: 'text-muted-foreground',
    maintenance: 'text-status-maintenance',
};

export default function Show({ page, status }: Props) {
    useLive(['status'], 30_000);
    useTimePreferences();
    useForcedTheme(page.theme === 'auto' ? null : page.theme);

    // The page is at the root of its own domain and under /status/ everywhere else...
    const address = usePage().url.split('?')[0].replace(/\/$/, '');
    const banner = banners[status.overall];
    const Icon = banner.icon;
    const affected = [
        ...status.services.filter((service) => service.status === 'down' || service.status === 'degraded'),
        ...status.monitors.filter((monitor) => displayStatus(monitor) === 'down'),
    ].map(({ name }) => name);

    return (
        <div className="mx-auto min-h-screen max-w-3xl px-4 py-10 sm:px-6 sm:py-16">
            <Head title={page.name} />

            <header className="flex items-start justify-between gap-4">
                <div className="flex min-w-0 items-center gap-4">
                    {page.logo_url && (
                        <img
                            src={page.logo_url}
                            alt=""
                            className="h-10 max-w-32 shrink-0 object-contain"
                            // A logo that fails to load leaves no gap next to the name...
                            onError={(event) => (event.currentTarget.hidden = true)}
                        />
                    )}
                    <div className="min-w-0">
                        <h1 className="text-2xl font-semibold tracking-tight">{page.name}</h1>
                        {page.description && <p className="mt-1 text-muted-foreground">{page.description}</p>}
                    </div>
                </div>
                <div className="flex shrink-0 items-center gap-2">
                    <GetUpdates address={address} canSubscribe={page.can_subscribe} />
                    {page.theme === 'auto' && <ThemeToggle />}
                </div>
            </header>

            <div className={cn('mt-8 flex items-center gap-3 rounded-xl border px-5 py-4', banner.className)}>
                <Icon className="size-6 shrink-0" />
                <div className="grid min-w-0 gap-0.5">
                    <p className="text-lg font-semibold text-foreground">
                        {status.overall === 'maintenance'
                            ? t('maintenance.public.overall')
                            : t(`status.overall.${status.overall}`)}
                    </p>
                    {affected.length > 0 && (
                        <p className="text-sm text-muted-foreground">
                            {t('status.affected', { monitors: affected.join(', ') })}
                        </p>
                    )}
                </div>
                <p className="ml-auto shrink-0 text-sm text-muted-foreground">
                    {t('status.updated', { time: formatRelative(status.generated_at) })}
                </p>
            </div>

            {status.announcements.length > 0 && (
                <ul className="mt-6 grid gap-3">
                    {status.announcements.map((announcement) => {
                        const level = announcementLevels[announcement.level];
                        const LevelIcon = level.icon;

                        return (
                            <li
                                key={`${announcement.title}-${announcement.posted_at}`}
                                className="flex items-start gap-3 rounded-xl border bg-card px-5 py-4"
                            >
                                <LevelIcon className={cn('mt-0.5 size-5 shrink-0', level.className)} />
                                <div className="grid min-w-0 gap-1">
                                    <p className="font-medium">{announcement.title}</p>
                                    {announcement.body && (
                                        <p className="text-sm whitespace-pre-line text-muted-foreground">
                                            {announcement.body}
                                        </p>
                                    )}
                                    <time dateTime={announcement.posted_at} className="text-xs text-subtle">
                                        {t('status.announcement.posted', {
                                            time: formatRelative(announcement.posted_at),
                                        })}
                                    </time>
                                </div>
                            </li>
                        );
                    })}
                </ul>
            )}

            {status.reports.length > 0 && (
                <ul className="mt-6 grid gap-3">
                    {status.reports.map((report, index) => (
                        <li key={index} className="flex items-start gap-3 rounded-xl border bg-card px-5 py-4">
                            <ServiceStatusDot status={report.status} className="mt-1.5" />
                            <div className="grid min-w-0 gap-3">
                                <p className="font-medium">
                                    {t(
                                        report.status === 'down' || report.status === 'degraded'
                                            ? `status.report.${report.status}`
                                            : 'status.report.other',
                                        { name: report.name },
                                    )}
                                </p>
                                {report.updates.map((update) => (
                                    <div key={`${update.posted_at}-${update.body}`} className="grid gap-1">
                                        <p className="text-sm break-words whitespace-pre-line text-muted-foreground">
                                            {update.body}
                                        </p>
                                        <time dateTime={update.posted_at} className="text-xs text-subtle">
                                            {t('status.announcement.posted', {
                                                time: formatRelative(update.posted_at),
                                            })}
                                        </time>
                                    </div>
                                ))}
                            </div>
                        </li>
                    ))}
                </ul>
            )}

            {status.services.length > 0 && (
                <ul className="mt-6 divide-y rounded-xl border bg-card">
                    {status.services.map((service, index) => (
                        <PublicServiceRow key={`${index}-${service.name}`} service={service} />
                    ))}
                </ul>
            )}

            {status.monitors.length === 0 && status.services.length === 0 ? (
                <section className="mt-6 rounded-xl border bg-card">
                    <p className="px-5 py-10 text-center text-sm text-muted-foreground">{t('status.empty')}</p>
                </section>
            ) : (
                groupRuns(status.monitors).map(({ group, monitors }, index) => {
                    // A page with only monitors, and none in a group, shows no heading at all...
                    const heading = group ?? (index > 0 || status.services.length > 0 ? t('status.ungrouped') : null);

                    return (
                        <section key={group ?? ''} className="mt-6">
                            {heading && (
                                <h2 className="mb-2 px-1 text-sm font-medium text-muted-foreground">{heading}</h2>
                            )}
                            <WindowedList
                                items={monitors}
                                total={status.monitors.length}
                                startsBelow={index > 0}
                                rowHeight={PUBLIC_ROW_HEIGHT}
                                className="rounded-xl border bg-card"
                                rowsClassName="divide-y"
                            >
                                {(monitor) => (
                                    <PublicMonitorRow
                                        key={monitor.name}
                                        monitor={monitor}
                                        historyStartsAt={status.history_starts_at}
                                    />
                                )}
                            </WindowedList>
                        </section>
                    );
                })
            )}

            {status.maintenance.length > 0 && <ScheduledMaintenance windows={status.maintenance} />}

            <section className="mt-10">
                <h2 className="text-sm font-semibold">{t('status.incidents')}</h2>
                {status.incidents.length === 0 ? (
                    <p className="mt-3 text-sm text-muted-foreground">{t('status.noIncidents')}</p>
                ) : (
                    <ul className="mt-3 divide-y rounded-xl border bg-card text-sm">
                        {status.incidents.map((incident) => (
                            <li
                                key={`${incident.name}-${incident.started_at}`}
                                className="flex flex-wrap items-center gap-x-4 gap-y-1 px-5 py-3"
                            >
                                <StatusDot status={incident.resolved_at ? 'up' : 'down'} still />
                                <span className="font-medium">{incident.name}</span>
                                <time dateTime={incident.started_at} className="font-mono text-muted-foreground">
                                    {formatDateMinute(incident.started_at)}
                                </time>
                                <span
                                    className={cn(
                                        'ml-auto',
                                        incident.resolved_at ? 'text-muted-foreground' : 'font-medium text-status-down',
                                    )}
                                >
                                    {incident.resolved_at
                                        ? t('status.lasted', {
                                              duration: formatSpan(incident.started_at, incident.resolved_at),
                                          })
                                        : t('status.ongoing')}
                                </span>
                            </li>
                        ))}
                    </ul>
                )}
            </section>

            <footer className="mt-16 grid justify-items-center gap-4 text-xs text-subtle">
                {page.footer_text && (
                    <p className="max-w-prose text-center text-sm whitespace-pre-line text-muted-foreground">
                        {page.footer_text}
                    </p>
                )}
                <p className="flex items-center gap-1.5">
                    {t('status.poweredBy')}
                    <Logo className="size-4" />
                    <span className="font-semibold text-muted-foreground">uppybase</span>
                </p>
            </footer>
        </div>
    );
}

type PublicMonitor = PublicStatus['monitors'][number];

/** Monitors in the order the server sent them, cut into runs that share a group. */
function groupRuns(monitors: PublicMonitor[]): { group: string | null; monitors: PublicMonitor[] }[] {
    const runs: { group: string | null; monitors: PublicMonitor[] }[] = [];

    for (const monitor of monitors) {
        const last = runs.at(-1);

        if (last && last.group === monitor.group) {
            last.monitors.push(monitor);
        } else {
            runs.push({ group: monitor.group, monitors: [monitor] });
        }
    }

    return runs;
}

const FEWEST_DAYS = 30;

/**
 * The days since the first one with something to show, and never fewer than a month of them. A phone has no room
 * for ninety bars, and the days before that hold nothing; the uptime figure is the same either way.
 */
function sinceFirst<Day>(days: Day[], hasData: (day: Day) => boolean): Day[] {
    const first = days.findIndex(hasData);
    const from = Math.min(first === -1 ? days.length : first, days.length - FEWEST_DAYS);

    return days.slice(Math.max(0, from));
}

const DAY = 24 * 60 * 60;
/** What a monitor measures on the page, until it has been drawn. */
const PUBLIC_ROW_HEIGHT = 121;

function PublicMonitorRow({ monitor, historyStartsAt }: { monitor: PublicMonitor; historyStartsAt: number }) {
    const state = displayStatus(monitor) as PublicState;
    const uptime = formatUptime(monitor.uptime);
    const isPhone = useIsPhone();
    const days = toBuckets(monitor.days, historyStartsAt, DAY);
    const buckets = isPhone ? sinceFirst(days, (day) => day.checks > 0) : days;

    return (
        <div role="listitem" className="px-5 py-4">
            <div className="flex items-center gap-3">
                <StatusDot status={state} />
                <span className="truncate font-medium">{monitor.name}</span>
                <span className={cn('ml-auto text-sm font-medium', tones[state])}>
                    {state === 'maintenance' ? t('maintenance.public.monitor') : t(`status.monitor.${state}`)}
                </span>
            </div>
            <UptimeBar buckets={buckets} label={t('monitors.bar.label', { uptime })} className="mt-3" />
            <div className="mt-2 flex justify-between font-mono text-xs text-subtle">
                <span>{t('status.daysAgo', { count: buckets.length })}</span>
                <span className="text-muted-foreground">{t('status.uptime', { uptime })}</span>
                <span>{t('status.today')}</span>
            </div>
        </div>
    );
}

const serviceTones: Record<PublicServiceStatus, string> = { ...tones, degraded: 'text-status-degraded' };

function serviceLabel(status: PublicServiceStatus): string {
    if (status === 'maintenance') {
        return t('maintenance.public.monitor');
    }

    return status === 'degraded' ? t('status.service.degraded') : t(`status.monitor.${status}`);
}

function PublicServiceRow({ service }: { service: PublicService }) {
    const uptime = formatUptime(service.uptime);
    const isPhone = useIsPhone();
    const days = isPhone ? sinceFirst(service.days, (day) => day.measured_seconds > 0) : service.days;

    return (
        <li className="px-5 py-4">
            <div className="flex items-center gap-3">
                <ServiceStatusDot status={service.status} />
                <span className="truncate font-medium">{service.name}</span>
                <span className={cn('ml-auto text-sm font-medium', serviceTones[service.status])}>
                    {serviceLabel(service.status)}
                </span>
            </div>
            <ServiceDaysBar
                days={days}
                label={t('status.service.bar', { count: days.length, uptime })}
                className="mt-3"
            />
            <div className="mt-2 flex justify-between font-mono text-xs text-subtle">
                <span>{t('status.daysAgo', { count: days.length })}</span>
                <span className="text-muted-foreground">{t('status.uptime', { uptime })}</span>
                <span>{t('status.today')}</span>
            </div>
            {service.parts.length > 0 && (
                <ul className="mt-3 grid gap-x-6 gap-y-2 border-t pt-3 sm:grid-cols-2">
                    {service.parts.map((part, index) => (
                        <li key={`${index}-${part.name}`} className="flex items-center gap-2 text-sm">
                            <ServiceStatusDot status={part.status} className="size-2" />
                            <span className="truncate">{part.name}</span>
                            <span className="ml-auto text-xs text-muted-foreground">{serviceLabel(part.status)}</span>
                        </li>
                    ))}
                </ul>
            )}
        </li>
    );
}

function ScheduledMaintenance({ windows }: { windows: PublicMaintenance[] }) {
    return (
        <section className="mt-10">
            <h2 className="text-sm font-semibold">{t('maintenance.public.title')}</h2>
            <ul className="mt-3 divide-y rounded-xl border bg-card text-sm">
                {windows.map((window) => (
                    <li key={`${window.title}-${window.starts_at}`} className="grid gap-1 px-5 py-3">
                        <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
                            <StatusDot status="maintenance" still />
                            <span className="font-medium">{window.title ?? t('maintenance.public.monitor')}</span>
                            {window.active && (
                                <span className="rounded-full border border-status-maintenance/40 px-1.5 text-[11px] text-status-maintenance">
                                    {t('maintenance.public.inProgress')}
                                </span>
                            )}
                            <time dateTime={window.starts_at} className="ml-auto font-mono text-muted-foreground">
                                {formatWindow(window.starts_at, window.ends_at)}
                            </time>
                        </div>
                        {window.recurrence && (
                            <p className="font-mono text-xs text-muted-foreground">
                                {formatSchedule(window.recurrence)}
                            </p>
                        )}
                        {window.description && <p className="text-muted-foreground">{window.description}</p>}
                        <p className="text-xs text-subtle">
                            {t('maintenance.public.affects', { monitors: window.affects.join(', ') })}
                        </p>
                    </li>
                ))}
            </ul>
        </section>
    );
}
