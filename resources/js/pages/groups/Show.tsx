import { Head, Link, router } from '@inertiajs/react';
import { ChevronLeft, ExternalLink, LogOut, Pause, Play, TriangleAlert, Wrench } from 'lucide-react';
import { useMemo, useState, type ReactNode } from 'react';

import { channelIcons } from '@/components/channel-icon';
import { LogSentence } from '@/components/log-entry';
import { filterHref } from '@/components/monitor-filters';
import {
    MonitorColumns,
    MonitorRow,
    ROW_HEIGHT,
    SLOW_MS,
    combine,
    type History,
    type Statuses,
} from '@/components/monitor-rows';
import { RowActions } from '@/components/row-actions';
import { ServiceStatusDot } from '@/components/service-status';
import { StatusDot, statusLabel, type DisplayStatus } from '@/components/status-dot';
import { Time } from '@/components/time';
import { Button } from '@/components/ui/button';
import { DropdownMenuItem, DropdownMenuSeparator } from '@/components/ui/dropdown-menu';
import { WindowedList } from '@/components/windowed-list';
import { useIsAdmin } from '@/hooks/use-is-admin';
import { useKept } from '@/hooks/use-kept';
import { useLive } from '@/hooks/use-live';
import { AppLayout } from '@/layouts/app-layout';
import { formatDateTime, formatSpan } from '@/lib/format';
import { t } from '@/lib/i18n';
import { formatMoment } from '@/lib/maintenance';
import { comparers } from '@/lib/monitor-sort';
import type { ChannelKind, IncidentSummary, LogEntry, MonitorGroup, MonitorListing } from '@/types';
import type { MonitorMaintenance } from '@/types/maintenance';
import type { ServiceStatus } from '@/types/services';

interface DownMonitor {
    id: string;
    name: string;
    since: string | null;
    cause: string | null;
    incident_id: string | null;
}

interface Props {
    group: MonitorGroup;
    status: DisplayStatus;
    monitors: MonitorListing[];
    statuses: Statuses;
    /** Follows right after the page itself. */
    history?: History;
    /** The monitors that are down, the latest first; only the first are named. */
    down: { total: number; monitors: DownMonitor[] };
    services: { id: string; name: string; status: ServiceStatus }[];
    /** Open ones first, then what was. */
    incidents: { open: number; latest: IncidentSummary[] };
    maintenance: (MonitorMaintenance & { covered: number })[];
    /** `null` for viewers, who cannot open them. */
    statusPages: { id: string; name: string; address: string; published: boolean; shared: boolean }[] | null;
    channels: { alert_all: number; chosen: { id: string; name: string; kind: ChannelKind; enabled: boolean }[] };
    /** `null` for viewers, who cannot read the log. */
    activity: LogEntry[] | null;
    offboarding: { started_by: string | null; created_at: string } | null;
}

/** How much of a list shows before someone asks for the rest. */
const SHOWN = 8;

export default function Show({
    group,
    status,
    monitors: listings,
    statuses,
    history: latestHistory,
    down,
    services,
    incidents,
    maintenance,
    statusPages,
    channels,
    activity,
    offboarding,
}: Props) {
    useLive(['status', 'statuses', 'down', 'incidents', 'offboarding']);
    useLive(['monitors', 'statuses', 'history', 'services', 'maintenance', 'activity'], SLOW_MS);
    const isAdmin = useIsAdmin();
    const history = useKept(latestHistory);
    const monitors = useMemo(
        () => combine(listings, statuses, history).toSorted(comparers.status),
        [listings, statuses, history],
    );
    const [showsAll, setShowsAll] = useState(false);
    const paused = monitors.filter((monitor) => monitor.paused).length;
    const url = `/groups/${group.id}`;

    return (
        <>
            <Head title={group.name} />

            <Link
                href="/monitors"
                className="inline-flex items-center gap-1 text-sm text-muted-foreground transition-colors hover:text-foreground"
            >
                <ChevronLeft className="size-4" /> {t('nav.monitors')}
            </Link>

            <div className="mt-2 flex flex-wrap items-start justify-between gap-4">
                <div className="grid min-w-0 gap-2">
                    <h1 className="flex items-center gap-3 text-2xl font-semibold tracking-tight">
                        <StatusDot status={status} className="size-3" />
                        <span className="sr-only">{statusLabel(status)}</span>
                        <span className="min-w-0 wrap-anywhere">{group.name}</span>
                    </h1>
                    <Counts statuses={statuses} group={group} />
                </div>
                {isAdmin && (
                    <div className="flex flex-wrap items-center gap-2">
                        <Button variant="outline" size="sm" asChild>
                            <Link href={`/maintenance/create?group=${group.id}`}>
                                <Wrench /> {t('monitors.group.planMaintenance')}
                            </Link>
                        </Button>
                        <RowActions label={t('monitors.group.actions', { name: group.name })}>
                            <DropdownMenuItem
                                disabled={paused === monitors.length}
                                onSelect={() => router.post(`${url}/pause`, {}, { preserveScroll: true })}
                            >
                                <Pause /> {t('monitors.group.pause')}
                            </DropdownMenuItem>
                            <DropdownMenuItem
                                disabled={paused === 0}
                                onSelect={() => router.delete(`${url}/pause`, { preserveScroll: true })}
                            >
                                <Play /> {t('monitors.group.resume')}
                            </DropdownMenuItem>
                            <DropdownMenuSeparator />
                            <DropdownMenuItem onSelect={() => router.visit(`${url}/offboarding`)}>
                                <LogOut /> {t('offboarding.open')}
                            </DropdownMenuItem>
                        </RowActions>
                    </div>
                )}
            </div>

            {offboarding && (
                <p className="mt-4 flex flex-wrap items-center gap-x-2 gap-y-1 rounded-xl border border-status-degraded/40 bg-status-degraded/10 px-4 py-3 text-sm">
                    <TriangleAlert aria-hidden className="size-4 shrink-0 text-status-degraded" />
                    <span className="min-w-0 flex-1">
                        {t(offboarding.started_by ? 'offboarding.startedBy' : 'offboarding.started', {
                            name: offboarding.started_by ?? '',
                            time: formatDateTime(offboarding.created_at),
                        })}
                    </span>
                    <Link href={`${url}/offboarding`} className="font-medium underline underline-offset-4">
                        {t('offboarding.continue')}
                    </Link>
                </p>
            )}

            <Down down={down} group={group} />

            <Part
                title={t('incidents.title')}
                note={incidents.open > 0 ? t('groupPage.open', { count: incidents.open }) : undefined}
                href={`/incidents?${new URLSearchParams({ group: group.name })}`}
                isEmpty={incidents.latest.length === 0}
                empty={t('groupPage.none.incidents')}
            >
                {incidents.latest.map((incident) => (
                    <li key={incident.id} className="flex flex-wrap items-baseline gap-x-3 gap-y-0.5 px-5 py-3 text-sm">
                        <Link href={`/incidents/${incident.id}`} className="font-medium hover:underline">
                            {incident.monitor?.name ?? incident.service?.name ?? t('incidents.unknown')}
                        </Link>
                        <span className="min-w-0 truncate text-muted-foreground">
                            {incident.cause ?? t('incidents.unknown')}
                        </span>
                        <span className="ml-auto flex items-baseline gap-3 text-xs text-muted-foreground">
                            {incident.resolved_at ? (
                                <>
                                    <Time value={incident.started_at} format="relative" />
                                    <span className="font-mono">
                                        {formatSpan(incident.started_at, incident.resolved_at)}
                                    </span>
                                </>
                            ) : (
                                <span className="text-status-down">
                                    {t('incidents.ongoingFor', {
                                        duration: formatSpan(incident.started_at, new Date().toISOString()),
                                    })}
                                </span>
                            )}
                        </span>
                    </li>
                ))}
            </Part>

            <Part
                title={t('maintenance.title')}
                href={`/maintenance?${new URLSearchParams({ search: group.name })}`}
                isEmpty={maintenance.length === 0}
                empty={t('groupPage.none.maintenance')}
            >
                <Folded items={maintenance}>
                    {(window) => (
                        <li
                            key={window.id}
                            className="flex flex-wrap items-baseline gap-x-3 gap-y-0.5 px-5 py-3 text-sm"
                        >
                            <span className="font-medium">{window.title}</span>
                            <span className="text-xs text-muted-foreground">
                                {t('groupPage.covered', { count: window.covered, total: monitors.length })}
                            </span>
                            <span className="ml-auto text-xs text-muted-foreground">
                                {window.active
                                    ? t('maintenance.monitor.active', { time: formatMoment(window.ends_at) })
                                    : t('maintenance.monitor.upcoming', { time: formatMoment(window.starts_at) })}
                            </span>
                        </li>
                    )}
                </Folded>
            </Part>

            <section className="mt-6">
                <Heading title={t('nav.monitors')} href={filterHref({ group: group.name })} />
                {monitors.length === 0 ? (
                    <Nothing>{t('groups.count.none')}</Nothing>
                ) : (
                    <div className="isolate rounded-xl border bg-card">
                        <MonitorColumns />
                        <WindowedList
                            items={showsAll ? monitors : monitors.slice(0, SHOWN)}
                            rowHeight={ROW_HEIGHT}
                            rowsClassName="divide-y"
                        >
                            {(monitor) => (
                                <MonitorRow key={monitor.id} monitor={monitor} isAdmin={isAdmin} selection={null} />
                            )}
                        </WindowedList>
                        {!showsAll && monitors.length > SHOWN && (
                            <ShowAll count={monitors.length} onShow={() => setShowsAll(true)} />
                        )}
                    </div>
                )}
            </section>

            <div className="grid gap-x-6 md:grid-cols-2">
                <Part
                    title={t('services.title')}
                    href="/services"
                    isEmpty={services.length === 0}
                    empty={t('groupPage.none.services')}
                >
                    <Folded items={services}>
                        {(service) => (
                            <li key={service.id} className="flex items-center gap-3 px-5 py-3 text-sm">
                                <ServiceStatusDot status={service.status} />
                                <Link
                                    href={`/services/${service.id}`}
                                    className="min-w-0 truncate font-medium hover:underline"
                                >
                                    {service.name}
                                </Link>
                                <span className="ml-auto shrink-0 text-xs text-muted-foreground">
                                    {t(`services.status.${service.status}`)}
                                </span>
                            </li>
                        )}
                    </Folded>
                </Part>

                {statusPages && (
                    <Part
                        title={t('nav.statusPages')}
                        href="/status-pages"
                        isEmpty={statusPages.length === 0}
                        empty={t('groupPage.none.statusPages')}
                    >
                        <Folded items={statusPages}>
                            {(page) => (
                                <li key={page.id} className="flex items-center gap-3 px-5 py-3 text-sm">
                                    <Link
                                        href={`/status-pages/${page.id}/edit`}
                                        className="min-w-0 truncate font-medium hover:underline"
                                    >
                                        {page.name}
                                    </Link>
                                    {page.shared && (
                                        <span className="shrink-0 text-xs text-muted-foreground">
                                            {t('groupPage.shared')}
                                        </span>
                                    )}
                                    {page.published ? (
                                        <a
                                            href={page.address}
                                            target="_blank"
                                            rel="noreferrer noopener"
                                            aria-label={t('groupPage.openPage', { name: page.name })}
                                            className="ml-auto shrink-0 rounded-sm text-muted-foreground outline-none hover:text-foreground focus-visible:ring-[3px] focus-visible:ring-ring/50"
                                        >
                                            <ExternalLink className="size-4" />
                                        </a>
                                    ) : (
                                        <span className="ml-auto shrink-0 text-xs text-muted-foreground">
                                            {t('statusPages.draft')}
                                        </span>
                                    )}
                                </li>
                            )}
                        </Folded>
                    </Part>
                )}

                <Part
                    title={t('groupPage.channels')}
                    note={
                        channels.alert_all > 0
                            ? t('groupPage.alertAll', { count: channels.alert_all, total: monitors.length })
                            : undefined
                    }
                    href={isAdmin ? '/notifications' : undefined}
                    isEmpty={channels.chosen.length === 0}
                    empty={t(channels.alert_all > 0 ? 'groupPage.none.chosen' : 'groupPage.none.channels')}
                >
                    <Folded items={channels.chosen}>
                        {(channel) => {
                            const Icon = channelIcons[channel.kind];

                            return (
                                <li key={channel.id} className="flex items-center gap-3 px-5 py-3 text-sm">
                                    <Icon aria-hidden className="size-4 shrink-0 text-muted-foreground" />
                                    {isAdmin ? (
                                        <Link
                                            href={`/notifications/${channel.id}/edit`}
                                            className="min-w-0 truncate font-medium hover:underline"
                                        >
                                            {channel.name}
                                        </Link>
                                    ) : (
                                        <span className="min-w-0 truncate font-medium">{channel.name}</span>
                                    )}
                                    {!channel.enabled && (
                                        <span className="ml-auto shrink-0 text-xs text-muted-foreground">
                                            {t('groupPage.disabled')}
                                        </span>
                                    )}
                                </li>
                            );
                        }}
                    </Folded>
                </Part>
            </div>

            {activity && (
                <Part
                    title={t('services.activity')}
                    href={`/logs?group=${group.id}`}
                    isEmpty={activity.length === 0}
                    empty={t('groupPage.none.activity')}
                >
                    {activity.map((entry) => (
                        <li key={entry.id} className="flex flex-wrap items-baseline gap-x-3 gap-y-1 px-5 py-3 text-sm">
                            <span>
                                <LogSentence entry={entry} canOpen={false} />
                            </span>
                            <span className="text-xs text-muted-foreground">{entry.actor_name}</span>
                            <Time
                                value={entry.created_at}
                                className="ml-auto font-mono text-xs text-muted-foreground"
                            />
                        </li>
                    ))}
                </Part>
            )}
        </>
    );
}

Show.layout = (page: ReactNode) => <AppLayout>{page}</AppLayout>;

/** How many monitors are in each status, each leading to those in the overview. */
function Counts({ statuses, group }: { statuses: Statuses; group: MonitorGroup }) {
    const all = Object.values(statuses).map(([status]) => status);

    return (
        <ul className="flex flex-wrap items-center gap-x-4 gap-y-1 text-sm text-muted-foreground">
            {(['down', 'degraded', 'up', 'maintenance', 'pending', 'paused'] as const).map((status) => {
                const count = all.filter((other) => other === status).length;

                return (
                    count > 0 && (
                        <li key={status}>
                            <Link
                                href={filterHref({ group: group.name, status })}
                                className="flex items-center gap-2 rounded-sm outline-none hover:text-foreground focus-visible:ring-[3px] focus-visible:ring-ring/50"
                            >
                                <StatusDot status={status} still />
                                <span className="font-mono text-foreground tabular-nums">{count}</span>
                                {statusLabel(status)}
                            </Link>
                        </li>
                    )
                );
            })}
        </ul>
    );
}

function Down({ down, group }: { down: Props['down']; group: MonitorGroup }) {
    if (down.total === 0) {
        return null;
    }

    return (
        <section
            aria-labelledby="down"
            className="mt-6 rounded-xl border border-status-down/30 bg-status-down/10 px-5 py-4"
        >
            <h2 id="down" className="font-semibold">
                {down.total === 1 ? t('groupPage.down.one') : t('groupPage.down.other', { count: down.total })}
            </h2>
            <ul className="mt-2 grid gap-2 text-sm">
                {down.monitors.map((monitor) => (
                    <li key={monitor.id} className="flex flex-wrap items-baseline gap-x-3">
                        <Link
                            href={monitor.incident_id ? `/incidents/${monitor.incident_id}` : `/monitors/${monitor.id}`}
                            className="font-medium hover:underline"
                        >
                            {monitor.name}
                        </Link>
                        {monitor.since && (
                            <span className="text-muted-foreground tabular-nums">
                                {t('groupPage.down.since', {
                                    time: formatDateTime(monitor.since),
                                    duration: formatSpan(monitor.since, new Date().toISOString()),
                                })}
                            </span>
                        )}
                        {monitor.cause && (
                            <span className="min-w-0 truncate text-muted-foreground">{monitor.cause}</span>
                        )}
                    </li>
                ))}
            </ul>
            {down.total > down.monitors.length && (
                <Link
                    href={filterHref({ group: group.name, status: 'down' })}
                    className="mt-3 inline-block text-sm font-medium underline underline-offset-4"
                >
                    {t('groupPage.showAll', { count: down.total })}
                </Link>
            )}
        </section>
    );
}

function Heading({ title, note, href }: { title: string; note?: string; href?: string }) {
    return (
        <div className="mb-2 flex items-baseline gap-3 text-xs">
            <h2 className="font-medium tracking-wide text-subtle uppercase">{title}</h2>
            {note && <span className="text-muted-foreground">{note}</span>}
            {href && (
                <Link
                    href={href}
                    aria-label={t('groupPage.viewAllOf', { title })}
                    className="ml-auto rounded-sm text-muted-foreground underline-offset-4 outline-none hover:text-foreground hover:underline focus-visible:ring-[3px] focus-visible:ring-ring/50"
                >
                    {t('groupPage.viewAll')}
                </Link>
            )}
        </div>
    );
}

function Nothing({ children }: { children: ReactNode }) {
    return <p className="rounded-xl border border-dashed px-5 py-3 text-sm text-muted-foreground">{children}</p>;
}

function Part({
    isEmpty,
    empty,
    children,
    ...heading
}: {
    title: string;
    note?: string;
    href?: string;
    isEmpty: boolean;
    empty: string;
    children: ReactNode;
}) {
    return (
        <section className="mt-6 min-w-0">
            <Heading {...heading} />
            {isEmpty ? <Nothing>{empty}</Nothing> : <ul className="divide-y rounded-xl border bg-card">{children}</ul>}
        </section>
    );
}

/** The first few of a list, and the rest once someone asks. */
function Folded<T>({ items, children }: { items: T[]; children: (item: T) => ReactNode }) {
    const [isOpen, setIsOpen] = useState(false);

    return (
        <>
            {(isOpen ? items : items.slice(0, SHOWN)).map(children)}
            {!isOpen && items.length > SHOWN && (
                <li>
                    <ShowAll count={items.length} onShow={() => setIsOpen(true)} />
                </li>
            )}
        </>
    );
}

function ShowAll({ count, onShow }: { count: number; onShow: () => void }) {
    return (
        <button
            type="button"
            onClick={onShow}
            className="w-full rounded-b-xl border-t px-5 py-2.5 text-left text-xs font-medium text-muted-foreground outline-none hover:text-foreground focus-visible:ring-[3px] focus-visible:ring-ring/50"
        >
            {t('groupPage.showAll', { count })}
        </button>
    );
}
